//! Calls SQLite. Everything here is safe to use from outside: a statement cannot live longer than
//! its database, and both stay on the thread that has opened it.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

enum Raw {}
enum RawStatement {}

type Destroy = isize;
/// SQLite makes a copy of the text.
const COPY: Destroy = -1;

const ROW: c_int = 100;
const DONE: c_int = 101;
const OPEN_READ_ONLY: c_int = 1;
const OPEN_READ_WRITE: c_int = 2;
const OPEN_CREATE: c_int = 4;
const LENGTH: c_int = 0;

unsafe extern "C" {
    fn sqlite3_open_v2(name: *const c_char, out: *mut *mut Raw, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close_v2(db: *mut Raw) -> c_int;
    fn sqlite3_errmsg(db: *mut Raw) -> *const c_char;
    fn sqlite3_error_offset(db: *mut Raw) -> c_int;
    fn sqlite3_extended_errcode(db: *mut Raw) -> c_int;
    fn sqlite3_busy_timeout(db: *mut Raw, ms: c_int) -> c_int;
    fn sqlite3_progress_handler(db: *mut Raw, steps: c_int, f: Option<unsafe extern "C" fn(*mut c_void) -> c_int>, data: *mut c_void);
    fn sqlite3_limit(db: *mut Raw, what: c_int, new: c_int) -> c_int;
    fn sqlite3_changes64(db: *mut Raw) -> i64;
    fn sqlite3_total_changes64(db: *mut Raw) -> i64;
    fn sqlite3_get_autocommit(db: *mut Raw) -> c_int;
    fn sqlite3_db_readonly(db: *mut Raw, name: *const c_char) -> c_int;
    fn sqlite3_prepare_v2(db: *mut Raw, sql: *const c_char, len: c_int, out: *mut *mut RawStatement, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(s: *mut RawStatement) -> c_int;
    fn sqlite3_reset(s: *mut RawStatement) -> c_int;
    fn sqlite3_finalize(s: *mut RawStatement) -> c_int;
    fn sqlite3_bind_parameter_count(s: *mut RawStatement) -> c_int;
    fn sqlite3_bind_null(s: *mut RawStatement, i: c_int) -> c_int;
    fn sqlite3_bind_int64(s: *mut RawStatement, i: c_int, v: i64) -> c_int;
    fn sqlite3_bind_double(s: *mut RawStatement, i: c_int, v: f64) -> c_int;
    fn sqlite3_bind_text(s: *mut RawStatement, i: c_int, v: *const c_char, n: c_int, d: Destroy) -> c_int;
    fn sqlite3_bind_blob(s: *mut RawStatement, i: c_int, v: *const c_void, n: c_int, d: Destroy) -> c_int;
    fn sqlite3_column_count(s: *mut RawStatement) -> c_int;
    fn sqlite3_column_name(s: *mut RawStatement, i: c_int) -> *const c_char;
    fn sqlite3_column_type(s: *mut RawStatement, i: c_int) -> c_int;
    fn sqlite3_column_int64(s: *mut RawStatement, i: c_int) -> i64;
    fn sqlite3_column_double(s: *mut RawStatement, i: c_int) -> f64;
    fn sqlite3_column_text(s: *mut RawStatement, i: c_int) -> *const u8;
    fn sqlite3_column_blob(s: *mut RawStatement, i: c_int) -> *const c_void;
    fn sqlite3_column_bytes(s: *mut RawStatement, i: c_int) -> c_int;
    fn sqlite3_libversion() -> *const c_char;
}

/// What SQLite has against something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub text: String,
    pub code: i32,
    /// The byte in the SQL where it is, if it is there.
    pub at: Option<usize>,
}

impl Fault {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), code: 0, at: None }
    }

    /// Another program has the file.
    pub fn is_busy(&self) -> bool {
        self.code & 0xff == 5
    }

    /// The user has stopped it.
    pub fn is_stopped(&self) -> bool {
        self.code & 0xff == 9
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

pub fn version() -> String {
    // SAFETY: a text that is always there.
    unsafe { CStr::from_ptr(sqlite3_libversion()) }.to_string_lossy().into_owned()
}

pub struct Database {
    raw: *mut Raw,
    /// Stops what goes on. SQLite has the address of it.
    stop: Arc<AtomicBool>,
}

unsafe extern "C" fn is_stopped(stop: *mut c_void) -> c_int {
    // SAFETY: `Database` keeps it as long as SQLite can call this.
    unsafe { &*stop.cast::<AtomicBool>() }.load(Ordering::Relaxed).into()
}

impl Database {
    /// Opens a file. Only `create` makes a new one.
    pub fn open(path: &str, create: bool, stop: Arc<AtomicBool>) -> Result<Self, Fault> {
        let name = CString::new(path).map_err(|_| Fault::new("the name of the file is wrong"))?;
        let mut raw = null_mut();
        let flags = OPEN_READ_WRITE | if create { OPEN_CREATE } else { 0 };
        // SAFETY: SQLite sets `raw` also when it fails, and it is closed then as well.
        let mut code = unsafe { sqlite3_open_v2(name.as_ptr(), &mut raw, flags, null()) };
        if code != 0 && !create {
            unsafe {
                sqlite3_close_v2(raw);
                code = sqlite3_open_v2(name.as_ptr(), &mut raw, OPEN_READ_ONLY, null());
            }
        }
        let db = Self { raw, stop };
        if code != 0 {
            return Err(db.fault(0));
        }
        unsafe {
            sqlite3_busy_timeout(raw, 1500);
            sqlite3_progress_handler(raw, 2000, Some(is_stopped), Arc::as_ptr(&db.stop).cast_mut().cast());
            // No cell and no statement is larger.
            sqlite3_limit(raw, LENGTH, 256 << 20);
        }
        Ok(db)
    }

    /// The last mistake. `before` are bytes of the SQL in front of the statement.
    fn fault(&self, before: usize) -> Fault {
        if self.raw.is_null() {
            return Fault::new("out of memory");
        }
        // SAFETY: the database is open. The text is copied.
        unsafe {
            let at = usize::try_from(sqlite3_error_offset(self.raw)).ok().map(|a| a + before);
            Fault { text: CStr::from_ptr(sqlite3_errmsg(self.raw)).to_string_lossy().into_owned(), code: sqlite3_extended_errcode(self.raw), at }
        }
    }

    /// The first statement in a text, and how many bytes of the text it took. There is none in an
    /// empty text or a comment.
    pub fn prepare(&self, sql: &str, from: usize) -> Result<(Option<Statement<'_>>, usize), Fault> {
        let rest = &sql[from..];
        let len = c_int::try_from(rest.len()).map_err(|_| Fault::new("the SQL is too long"))?;
        if rest.contains('\0') {
            return Err(Fault::new("there is a NUL letter in the SQL"));
        }
        let (mut raw, mut tail) = (null_mut(), null());
        // SAFETY: the length is that of the text, and `tail` points into it.
        unsafe {
            if sqlite3_prepare_v2(self.raw, rest.as_ptr().cast(), len, &mut raw, &mut tail) != 0 {
                return Err(self.fault(from));
            }
            let used = tail.offset_from(rest.as_ptr().cast()) as usize;
            Ok(((!raw.is_null()).then_some(Statement { raw, db: self, from }), from + used))
        }
    }

    /// One statement with values for its `?1`, `?2` and so on.
    pub fn ask(&self, sql: &str, values: &[Value]) -> Result<Statement<'_>, Fault> {
        let mut s = self.prepare(sql, 0)?.0.ok_or_else(|| Fault::new("there is no statement"))?;
        s.bind(values)?;
        Ok(s)
    }

    /// Runs one statement that answers nothing. Returns how many rows it changed.
    pub fn run(&self, sql: &str, values: &[Value]) -> Result<i64, Fault> {
        let mut s = self.ask(sql, values)?;
        while s.step()? {}
        Ok(self.changes())
    }

    /// The first value of the first row.
    pub fn number(&self, sql: &str, values: &[Value]) -> Result<i64, Fault> {
        let mut s = self.ask(sql, values)?;
        Ok(if s.step()? { s.int(0) } else { 0 })
    }

    /// Does something whole or not at all.
    pub fn whole<T>(&self, work: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
        self.run("SAVEPOINT browser", &[])?;
        let done = work();
        if done.is_err() {
            // What was stopped does not stop this.
            let stopped = self.stop.swap(false, Ordering::Relaxed);
            _ = self.run("ROLLBACK TO browser", &[]);
            _ = self.run("RELEASE browser", &[]);
            self.stop.store(stopped, Ordering::Relaxed);
            return done;
        }
        if let Err(e) = self.run("RELEASE browser", &[]) {
            _ = self.run("ROLLBACK TO browser", &[]);
            _ = self.run("RELEASE browser", &[]);
            return Err(e);
        }
        done
    }

    /// Rows that the last statement changed.
    pub fn changes(&self) -> i64 {
        unsafe { sqlite3_changes64(self.raw) }
    }

    pub fn total_changes(&self) -> i64 {
        unsafe { sqlite3_total_changes64(self.raw) }
    }

    /// Whether a `BEGIN` waits for its end.
    pub fn is_open_ended(&self) -> bool {
        unsafe { sqlite3_get_autocommit(self.raw) == 0 }
    }

    pub fn is_read_only(&self) -> bool {
        unsafe { sqlite3_db_readonly(self.raw, c"main".as_ptr()) == 1 }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // SAFETY: no statement lives longer than the database. An open transaction is rolled back.
        unsafe { sqlite3_close_v2(self.raw) };
    }
}

pub struct Statement<'a> {
    raw: *mut RawStatement,
    db: &'a Database,
    from: usize,
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: it is there, and nothing uses it after this.
        unsafe { sqlite3_finalize(self.raw) };
    }
}

impl Statement<'_> {
    pub fn parameters(&self) -> usize {
        unsafe { sqlite3_bind_parameter_count(self.raw) as usize }
    }

    pub fn bind(&mut self, values: &[Value]) -> Result<(), Fault> {
        for (i, v) in values.iter().enumerate() {
            let i = i as c_int + 1;
            let len = |n: usize| c_int::try_from(n).map_err(|_| Fault::new("the value is too long"));
            // SAFETY: texts and blobs are copied before this returns.
            let code = unsafe {
                match v {
                    Value::Null => sqlite3_bind_null(self.raw, i),
                    Value::Int(n) => sqlite3_bind_int64(self.raw, i, *n),
                    Value::Real(n) => sqlite3_bind_double(self.raw, i, *n),
                    Value::Text(t) => sqlite3_bind_text(self.raw, i, t.as_ptr().cast(), len(t.len())?, COPY),
                    Value::Blob(b) => sqlite3_bind_blob(self.raw, i, b.as_ptr().cast(), len(b.len())?, COPY),
                }
            };
            if code != 0 {
                return Err(self.db.fault(self.from));
            }
        }
        Ok(())
    }

    /// Goes to the next row. Returns whether there is one.
    pub fn step(&mut self) -> Result<bool, Fault> {
        match unsafe { sqlite3_step(self.raw) } {
            ROW => Ok(true),
            DONE => Ok(false),
            _ => Err(self.db.fault(self.from)),
        }
    }

    /// To run it once more with other values.
    pub fn again(&mut self, values: &[Value]) -> Result<(), Fault> {
        unsafe { sqlite3_reset(self.raw) };
        self.bind(values)
    }

    pub fn columns(&self) -> usize {
        unsafe { sqlite3_column_count(self.raw) as usize }
    }

    pub fn name(&self, i: usize) -> String {
        // SAFETY: the text stays until the statement ends. There is none for a wrong number.
        unsafe {
            let p = sqlite3_column_name(self.raw, i as c_int);
            if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }

    pub fn int(&self, i: usize) -> i64 {
        unsafe { sqlite3_column_int64(self.raw, i as c_int) }
    }

    pub fn is_null(&self, i: usize) -> bool {
        unsafe { sqlite3_column_type(self.raw, i as c_int) == 5 }
    }

    pub fn text(&self, i: usize) -> String {
        match self.cell(i, usize::MAX).0 {
            Value::Text(t) => t,
            Value::Int(n) => n.to_string(),
            _ => String::new(),
        }
    }

    /// A cell with at most `most` bytes of a text or blob, and how many bytes it has.
    pub fn cell(&self, i: usize, most: usize) -> (Value, usize) {
        let c = i as c_int;
        // SAFETY: the bytes stay until the next step, and are copied. What has none has no address.
        unsafe {
            let bytes = |p: *const u8| {
                let n = sqlite3_column_bytes(self.raw, c) as usize;
                if p.is_null() { (&[][..], 0) } else { (std::slice::from_raw_parts(p, n), n) }
            };
            match sqlite3_column_type(self.raw, c) {
                1 => (Value::Int(sqlite3_column_int64(self.raw, c)), 8),
                2 => (Value::Real(sqlite3_column_double(self.raw, c)), 8),
                3 => {
                    let (b, n) = bytes(sqlite3_column_text(self.raw, c));
                    let mut end = b.len().min(most);
                    // Not in the middle of a letter.
                    while end > 0 && end < b.len() && b[end] & 0xc0 == 0x80 {
                        end -= 1;
                    }
                    (Value::Text(String::from_utf8_lossy(&b[..end]).into_owned()), n)
                }
                4 => {
                    let (b, n) = bytes(sqlite3_column_blob(self.raw, c).cast());
                    (Value::Blob(b[..n.min(most)].to_vec()), n)
                }
                _ => (Value::Null, 0),
            }
        }
    }
}
