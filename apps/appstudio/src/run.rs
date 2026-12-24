//! Runs the app that is being made in a process of its own, so that whatever it does cannot stop
//! the studio, and collects what it writes.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// The BASIC of the system.
pub const PROGRAM: &str = "/sys/apps/basic";
/// Of what a program writes, so much is kept.
const MOST: usize = 128 << 10;

#[derive(Debug, Default)]
struct Output {
    text: Vec<u8>,
    /// The result, once it has ended.
    ended: Option<i32>,
}

pub struct Run {
    child: Arc<Mutex<Child>>,
    output: Arc<Mutex<Output>>,
    /// The program that runs, which is deleted at the end.
    file: String,
    pub stopped: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads until the end. A program that writes without an end is slowed down, not the studio.
fn collect(mut from: impl Read + Send + 'static, to: Arc<Mutex<Output>>, wake: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        let mut part = vec![0; 16 << 10];
        while let Ok(n @ 1..) = from.read(&mut part) {
            let mut o = lock(&to);
            o.text.extend_from_slice(&part[..n]);
            if o.text.len() > 2 * MOST {
                let cut = o.text.len() - MOST;
                // The rest begins with a whole line.
                let cut = o.text[cut..].iter().position(|b| *b == b'\n').map_or(cut, |n| cut + n + 1);
                o.text.drain(..cut);
            }
            drop(o);
            wake();
            thread::sleep(Duration::from_millis(8));
        }
    });
}

impl Run {
    /// Writes the program beside the project, where its files are, and starts it. `file` is its
    /// path, and `wake` is called when there is something new.
    pub fn start(program: &str, args: &[&str], file: &str, text: &str, wake: impl Fn() + Clone + Send + 'static) -> Result<Self, String> {
        let folder = file.rsplit_once('/').map_or(".", |f| f.0);
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(file, text)).map_err(|e| format!("{file}: {e}"))?;
        let started = Command::new(program).args(args).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = started.map_err(|e| {
            _ = std::fs::remove_file(file);
            format!("{program}: {e}")
        })?;
        let output = Arc::<Mutex<Output>>::default();
        if let Some(o) = child.stdout.take() {
            collect(o, output.clone(), wake.clone());
        }
        if let Some(o) = child.stderr.take() {
            collect(o, output.clone(), wake.clone());
        }
        let child = Arc::new(Mutex::new(child));
        let run = Self { child: child.clone(), output: output.clone(), file: file.into(), stopped: false };
        thread::spawn(move || {
            let code = loop {
                match lock(&child).try_wait() {
                    Ok(Some(s)) => break s.code().unwrap_or(-1),
                    Ok(None) => {}
                    Err(_) => break -1,
                }
                thread::sleep(Duration::from_millis(40));
            };
            // What it wrote last is still on its way.
            thread::sleep(Duration::from_millis(60));
            lock(&output).ended = Some(code);
            wake();
        });
        Ok(run)
    }

    pub fn stop(&mut self) {
        if self.ended().is_none() {
            self.stopped = lock(&self.child).kill().is_ok();
        }
    }

    /// The result of the program, once it has ended.
    pub fn ended(&self) -> Option<i32> {
        lock(&self.output).ended
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&lock(&self.output).text).replace('\r', "")
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop();
        _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Runs this test program again with something to do; see [`helper`].
    fn start(what: &str) -> (Run, String) {
        let me = std::env::current_exe().unwrap();
        let file = std::env::temp_dir().join(format!("appstudio-run-{}-{what}.bas", std::process::id())).to_string_lossy().replace('\\', "/");
        // The helper reads the program to know what to do.
        let r = Run::start(&me.to_string_lossy(), &["--exact", "run::tests::helper", "--nocapture", "--test-threads=1", "--skip", &file], &file, what, || {}).unwrap();
        (r, file)
    }

    #[test]
    fn helper() {
        let Some(file) = std::env::args().find(|a| a.contains("appstudio-run-")) else { return };
        match std::fs::read_to_string(file).unwrap().as_str() {
            "endless" => loop {
                println!("again and again");
            },
            _ => println!("hello from the app"),
        }
    }

    fn wait(until: impl Fn() -> bool) {
        let start = Instant::now();
        while !until() {
            assert!(start.elapsed() < Duration::from_secs(60), "too late");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn what_a_program_writes_is_collected() {
        let (r, file) = start("short");
        wait(|| r.ended().is_some());
        assert!(r.text().contains("hello from the app"), "{}", r.text());
        drop(r);
        assert!(!std::path::Path::new(&file).exists());
    }

    #[test]
    fn an_endless_program_can_be_stopped() {
        let (mut r, _) = start("endless");
        wait(|| r.text().len() > MOST);
        assert!(r.ended().is_none() && lock(&r.output).text.len() <= 2 * MOST + (16 << 10));
        r.stop();
        wait(|| r.ended().is_some());
        assert!(r.stopped);
    }

    #[test]
    fn a_missing_program_is_told() {
        let file = std::env::temp_dir().join(format!("appstudio-run-none-{}.bas", std::process::id())).to_string_lossy().replace('\\', "/");
        assert!(Run::start("/no/such/program", &[], &file, "x", || {}).is_err());
        assert!(!std::path::Path::new(&file).exists());
    }
}
