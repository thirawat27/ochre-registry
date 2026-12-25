//! Connections of the preview and of the tests, which do not run in Ochre. Without encryption: they
//! only talk to servers on the computer of the developer.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use abi::err;
use rt::http::{Error, Link, Secrecy, System, Url};
use rt::net::SessionInfo;

pub struct Host(Instant);

impl Default for Host {
    fn default() -> Self {
        Self(Instant::now())
    }
}

struct Tcp(TcpStream);

fn net(e: std::io::Error) -> Error {
    Error::Net(-match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => err::ETIMEDOUT,
        ErrorKind::ConnectionRefused => err::ECONNREFUSED,
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => err::EHOSTUNREACH,
        _ => err::EPIPE,
    })
}

impl Link for Tcp {
    fn write_all(&mut self, data: &[u8]) -> Result<(), Error> {
        self.0.write_all(data).map_err(net)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        self.0.read(buf).map_err(net)
    }

    fn is_quiet(&self) -> bool {
        _ = self.0.set_nonblocking(true);
        let r = self.0.peek(&mut [0]);
        _ = self.0.set_nonblocking(false);
        r.is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
    }
}

impl System for Host {
    fn connect(&self, url: &Url, _: &Secrecy) -> Result<(Box<dyn Link>, Option<SessionInfo>), Error> {
        if url.https {
            return Err(Error::BadRequest("https only works in Ochre"));
        }
        let s = TcpStream::connect((url.host.trim_matches(['[', ']']), url.port)).map_err(net)?;
        _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        Ok((Box::new(Tcp(s)), None))
    }

    fn uptime_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }

    fn unix_time(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    fn sleep_ms(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}
