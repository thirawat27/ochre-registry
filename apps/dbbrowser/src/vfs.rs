//! How SQLite reaches files: with those of Rust's standard library.
//!
//! There are no locks for files in Ochre. As the program `sqlite` does, a folder `FILE.lock` beside
//! the database keeps other programs out while this one reads or writes.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const OK: c_int = 0;
const BUSY: c_int = 5;
const IOERR: c_int = 10;
const NOT_FOUND: c_int = 12;
const FULL: c_int = 13;
const CANNOT_OPEN: c_int = 14;
const READ: c_int = IOERR | 1 << 8;
const SHORT_READ: c_int = IOERR | 2 << 8;
const WRITE: c_int = IOERR | 3 << 8;
const SYNC: c_int = IOERR | 4 << 8;
const TRUNCATE: c_int = IOERR | 6 << 8;
const SIZE: c_int = IOERR | 7 << 8;
const DELETE: c_int = IOERR | 10 << 8;
const LOCK: c_int = IOERR | 15 << 8;
const DELETE_NOTHING: c_int = IOERR | 23 << 8;

const OPEN_READ_ONLY: c_int = 1;
const OPEN_READ_WRITE: c_int = 2;
const OPEN_CREATE: c_int = 4;
const OPEN_DELETE_AFTER: c_int = 8;
const OPEN_EXCLUSIVE: c_int = 16;

const SHARED: c_int = 1;
const LONGEST_PATH: c_int = 1024;

type Call<T> = Option<unsafe extern "C" fn(*mut Opened, T) -> c_int>;

#[repr(C)]
struct Methods {
    version: c_int,
    close: Option<unsafe extern "C" fn(*mut Opened) -> c_int>,
    read: Option<unsafe extern "C" fn(*mut Opened, *mut c_void, c_int, i64) -> c_int>,
    write: Option<unsafe extern "C" fn(*mut Opened, *const c_void, c_int, i64) -> c_int>,
    truncate: Call<i64>,
    sync: Call<c_int>,
    size: Call<*mut i64>,
    lock: Call<c_int>,
    unlock: Call<c_int>,
    is_reserved: Call<*mut c_int>,
    control: Option<unsafe extern "C" fn(*mut Opened, c_int, *mut c_void) -> c_int>,
    sector: Option<unsafe extern "C" fn(*mut Opened) -> c_int>,
    traits: Option<unsafe extern "C" fn(*mut Opened) -> c_int>,
}

#[repr(C)]
struct Vfs {
    version: c_int,
    file_size: c_int,
    longest_path: c_int,
    next: *mut Vfs,
    name: *const c_char,
    data: *mut c_void,
    open: Option<unsafe extern "C" fn(*mut Vfs, *const c_char, *mut Opened, c_int, *mut c_int) -> c_int>,
    delete: Option<unsafe extern "C" fn(*mut Vfs, *const c_char, c_int) -> c_int>,
    access: Option<unsafe extern "C" fn(*mut Vfs, *const c_char, c_int, *mut c_int) -> c_int>,
    full_path: Option<unsafe extern "C" fn(*mut Vfs, *const c_char, c_int, *mut c_char) -> c_int>,
    libraries: [Option<unsafe extern "C" fn()>; 4],
    random: Option<unsafe extern "C" fn(*mut Vfs, c_int, *mut c_char) -> c_int>,
    sleep: Option<unsafe extern "C" fn(*mut Vfs, c_int) -> c_int>,
    time: Option<unsafe extern "C" fn(*mut Vfs, *mut f64) -> c_int>,
    last_error: Option<unsafe extern "C" fn(*mut Vfs, c_int, *mut c_char) -> c_int>,
    exact_time: Option<unsafe extern "C" fn(*mut Vfs, *mut i64) -> c_int>,
}

unsafe extern "C" {
    fn sqlite3_vfs_register(vfs: *mut Vfs, default: c_int) -> c_int;
}

/// A file as SQLite sees it.
#[repr(C)]
struct Opened {
    methods: *const Methods,
    file: *mut Disk,
}

struct Disk {
    file: File,
    path: String,
    /// The lock that SQLite has asked for.
    level: c_int,
    /// Whether the folder is there because of us.
    holds: bool,
    writes: bool,
    delete_after: bool,
}

static METHODS: Methods = Methods {
    version: 1,
    close: Some(close),
    read: Some(read),
    write: Some(write),
    truncate: Some(truncate),
    sync: Some(sync),
    size: Some(size),
    lock: Some(lock),
    unlock: Some(unlock),
    is_reserved: Some(is_reserved),
    control: Some(control),
    sector: Some(sector),
    traits: Some(traits),
};

/// The folder that locks a database.
pub fn lock_of(path: &str) -> String {
    format!("{path}.lock")
}

unsafe fn text(p: *const c_char) -> Option<String> {
    // SAFETY: SQLite gives texts that end with a 0, or none.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_str().ok().map(str::to_owned))?
}

fn random_number() -> u64 {
    RandomState::new().build_hasher().finish()
}

unsafe extern "C" fn open(_: *mut Vfs, name: *const c_char, out: *mut Opened, flags: c_int, done: *mut c_int) -> c_int {
    // SAFETY: SQLite gives room for an `Opened`, and calls `close` only if `methods` is there.
    unsafe {
        (*out).methods = null();
        let path = if name.is_null() { Some(format!("{}/sqlite-{:x}", std::env::temp_dir().display(), random_number())) } else { text(name) };
        let Some(path) = path else { return CANNOT_OPEN };
        let creates = flags & OPEN_CREATE != 0;
        let with = |writes: bool| {
            let mut o = OpenOptions::new();
            o.read(true).write(writes);
            if writes && creates {
                if flags & OPEN_EXCLUSIVE != 0 {
                    o.create_new(true)
                } else {
                    o.create(true)
                };
            }
            o.open(&path).map(|f| (f, writes))
        };
        let wants = flags & OPEN_READ_WRITE != 0;
        let opened = with(wants).or_else(|e| if wants && !creates { with(false) } else { Err(e) });
        // A folder can be opened to be read.
        let Some((file, writes)) = opened.ok().filter(|(f, _)| f.metadata().is_ok_and(|m| m.is_file())) else { return CANNOT_OPEN };
        if !done.is_null() {
            *done = if writes { flags } else { flags & !(OPEN_READ_WRITE | OPEN_CREATE) | OPEN_READ_ONLY };
        }
        let disk = Disk { file, path, level: 0, holds: false, writes, delete_after: flags & OPEN_DELETE_AFTER != 0 };
        (*out).file = Box::into_raw(Box::new(disk));
        (*out).methods = &METHODS;
    }
    OK
}

unsafe fn disk<'a>(f: *mut Opened) -> &'a mut Disk {
    // SAFETY: it was opened and not closed yet, and one thread uses it.
    unsafe { &mut *(*f).file }
}

unsafe extern "C" fn close(f: *mut Opened) -> c_int {
    unsafe {
        unlock(f, 0);
        let d = *Box::from_raw((*f).file);
        (*f).methods = null();
        if d.delete_after {
            drop(d.file);
            _ = fs::remove_file(&d.path);
        }
    }
    OK
}

unsafe extern "C" fn read(f: *mut Opened, to: *mut c_void, n: c_int, at: i64) -> c_int {
    let (d, to) = unsafe { (disk(f), std::slice::from_raw_parts_mut(to.cast::<u8>(), n as usize)) };
    if d.file.seek(SeekFrom::Start(at as u64)).is_err() {
        return READ;
    }
    let mut got = 0;
    while got < to.len() {
        match d.file.read(&mut to[got..]) {
            Ok(0) => {
                // What is behind the end counts as zeros.
                to[got..].fill(0);
                return SHORT_READ;
            }
            Ok(n) => got += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return READ,
        }
    }
    OK
}

unsafe extern "C" fn write(f: *mut Opened, from: *const c_void, n: c_int, at: i64) -> c_int {
    let (d, from) = unsafe { (disk(f), std::slice::from_raw_parts(from.cast::<u8>(), n as usize)) };
    match d.file.seek(SeekFrom::Start(at as u64)).and_then(|_| d.file.write_all(from)) {
        Ok(()) => OK,
        Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::WriteZero) => FULL,
        Err(_) => WRITE,
    }
}

unsafe extern "C" fn truncate(f: *mut Opened, size: i64) -> c_int {
    if unsafe { disk(f) }.file.set_len(size as u64).is_ok() { OK } else { TRUNCATE }
}

unsafe extern "C" fn sync(f: *mut Opened, _: c_int) -> c_int {
    if unsafe { disk(f) }.file.sync_all().is_ok() { OK } else { SYNC }
}

unsafe extern "C" fn size(f: *mut Opened, out: *mut i64) -> c_int {
    let Ok(m) = unsafe { disk(f) }.file.metadata() else { return SIZE };
    unsafe { *out = m.len() as i64 };
    OK
}

unsafe extern "C" fn lock(f: *mut Opened, level: c_int) -> c_int {
    let d = unsafe { disk(f) };
    if d.level == 0 {
        match fs::create_dir(lock_of(&d.path)) {
            Ok(()) => d.holds = true,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => return BUSY,
            // Nobody can write on a disk where nothing can be made.
            Err(_) if !d.writes => {}
            Err(_) => return LOCK,
        }
    }
    d.level = d.level.max(level);
    OK
}

unsafe extern "C" fn unlock(f: *mut Opened, level: c_int) -> c_int {
    let d = unsafe { disk(f) };
    d.level = d.level.min(level);
    if d.level == 0 && std::mem::take(&mut d.holds) {
        _ = fs::remove_dir(lock_of(&d.path));
    }
    OK
}

unsafe extern "C" fn is_reserved(f: *mut Opened, out: *mut c_int) -> c_int {
    let d = unsafe { disk(f) };
    unsafe { *out = (d.level < SHARED && fs::exists(lock_of(&d.path)).unwrap_or(false)).into() };
    OK
}

unsafe extern "C" fn control(_: *mut Opened, _: c_int, _: *mut c_void) -> c_int {
    NOT_FOUND
}

unsafe extern "C" fn sector(_: *mut Opened) -> c_int {
    4096
}

unsafe extern "C" fn traits(_: *mut Opened) -> c_int {
    0
}

unsafe extern "C" fn delete(_: *mut Vfs, name: *const c_char, _: c_int) -> c_int {
    let Some(path) = (unsafe { text(name) }) else { return DELETE };
    match fs::remove_file(path) {
        Ok(()) => OK,
        Err(e) if e.kind() == ErrorKind::NotFound => DELETE_NOTHING,
        Err(_) => DELETE,
    }
}

unsafe extern "C" fn access(_: *mut Vfs, name: *const c_char, what: c_int, out: *mut c_int) -> c_int {
    // 0 asks whether it exists, 1 whether it can be written too.
    let there = unsafe { text(name) }.and_then(|p| fs::metadata(p).ok()).is_some_and(|m| what != 1 || !m.permissions().readonly());
    unsafe { *out = there.into() };
    OK
}

unsafe extern "C" fn full_path(_: *mut Vfs, name: *const c_char, room: c_int, out: *mut c_char) -> c_int {
    // Only whole paths are opened here.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes_with_nul();
    if name.len() > room as usize {
        return CANNOT_OPEN;
    }
    unsafe { out.cast::<u8>().copy_from_nonoverlapping(name.as_ptr(), name.len()) };
    OK
}

unsafe extern "C" fn random(_: *mut Vfs, n: c_int, out: *mut c_char) -> c_int {
    let out = unsafe { std::slice::from_raw_parts_mut(out.cast::<u8>(), n as usize) };
    for part in out.chunks_mut(8) {
        part.copy_from_slice(&random_number().to_le_bytes()[..part.len()]);
    }
    n
}

unsafe extern "C" fn sleep(_: *mut Vfs, micros: c_int) -> c_int {
    std::thread::sleep(Duration::from_micros(micros.max(0) as u64));
    micros
}

/// Thousandths of a second since the beginning of the Julian days.
unsafe extern "C" fn exact_time(_: *mut Vfs, out: *mut i64) -> c_int {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    unsafe { *out = now + 210_866_760_000_000 };
    OK
}

unsafe extern "C" fn time(v: *mut Vfs, out: *mut f64) -> c_int {
    let mut now = 0;
    unsafe {
        exact_time(v, &mut now);
        *out = now as f64 / 86_400_000.0;
    }
    OK
}

unsafe extern "C" fn last_error(_: *mut Vfs, _: c_int, _: *mut c_char) -> c_int {
    0
}

#[unsafe(no_mangle)]
extern "C" fn sqlite3_os_init() -> c_int {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let vfs = Vfs {
            version: 2,
            file_size: size_of::<Opened>() as c_int,
            longest_path: LONGEST_PATH,
            next: null_mut(),
            name: c"ochre".as_ptr(),
            data: null_mut(),
            open: Some(open),
            delete: Some(delete),
            access: Some(access),
            full_path: Some(full_path),
            libraries: [None; 4],
            random: Some(random),
            sleep: Some(sleep),
            time: Some(time),
            last_error: Some(last_error),
            exact_time: Some(exact_time),
        };
        // SAFETY: SQLite keeps it, so it lives for ever.
        unsafe { sqlite3_vfs_register(Box::leak(Box::new(vfs)), 1) };
    });
    OK
}

#[unsafe(no_mangle)]
extern "C" fn sqlite3_os_end() -> c_int {
    OK
}
