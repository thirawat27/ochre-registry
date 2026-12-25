//! The few functions of a C library that SQLite calls (see `build.rs`).

use std::alloc::{Layout, alloc, dealloc, realloc};
use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;

/// Before every piece of memory stands how large it is.
const HEAD: usize = 16;

fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(HEAD)?, HEAD).ok()
}

#[unsafe(no_mangle)]
extern "C" fn dbbrowser_malloc(size: usize) -> *mut c_void {
    let Some(l) = layout(size) else { return null_mut() };
    // SAFETY: the size is not 0, and the head fits before what is given out.
    unsafe {
        let p = alloc(l);
        if p.is_null() {
            return null_mut();
        }
        p.cast::<usize>().write(size);
        p.add(HEAD).cast()
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_free(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    // SAFETY: it comes from `dbbrowser_malloc`, so its size stands before it.
    unsafe {
        let p = p.cast::<u8>().sub(HEAD);
        if let Some(l) = layout(p.cast::<usize>().read()) {
            dealloc(p, l);
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_realloc(p: *mut c_void, size: usize) -> *mut c_void {
    if p.is_null() {
        return dbbrowser_malloc(size);
    }
    // SAFETY: as above. The old piece stays when there is no room for the new one.
    unsafe {
        let old = p.cast::<u8>().sub(HEAD);
        let (Some(before), Some(after)) = (layout(old.cast::<usize>().read()), layout(size)) else { return null_mut() };
        let new = realloc(old, before, after.size());
        if new.is_null() {
            return null_mut();
        }
        new.cast::<usize>().write(size);
        new.add(HEAD).cast()
    }
}

#[unsafe(no_mangle)]
extern "C" fn dbbrowser_log(x: f64) -> f64 {
    x.ln()
}

/// Counted from 0.
fn day_of_year(year: i32, month: u32, day: u32) -> c_int {
    const BEFORE: [c_int; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leaps = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    BEFORE[(month as usize - 1) % 12] + day as c_int - 1 + c_int::from(leaps && month > 2)
}

/// The beginning of `struct tm`, which is all that SQLite reads.
#[repr(C)]
struct Tm {
    fields: [c_int; 9],
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm {
    let zone = rt::config_get(rt::abi::config::TZ_OFFSET) * 60;
    // SAFETY: SQLite gives a time and room for the answer.
    unsafe {
        let Ok(t) = u64::try_from((*time).saturating_add(zone)) else { return null_mut() };
        let (year, month, day, hour, minute, second) = rt::time::civil(t);
        let weekday = (t / 86400 + 4) % 7;
        let all = [
            second as c_int,
            minute as c_int,
            hour as c_int,
            day as c_int,
            month as c_int - 1,
            year - 1900,
            weekday as c_int,
            day_of_year(year, month, day),
            0,
        ];
        out.write(Tm { fields: all });
    }
    out
}

/// The bytes of a text up to its end, or to `most` of them.
unsafe fn bytes<'a>(s: *const c_char, most: usize) -> &'a [u8] {
    let mut n = 0;
    // SAFETY: the text ends with a 0, or has at least `most` bytes.
    unsafe {
        while n < most && *s.add(n) != 0 {
            n += 1;
        }
        std::slice::from_raw_parts(s.cast(), n)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strlen(s: *const c_char) -> usize {
    unsafe { bytes(s, usize::MAX) }.len()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_memchr(s: *const c_void, c: c_int, n: usize) -> *mut c_void {
    let all = unsafe { std::slice::from_raw_parts(s.cast::<u8>(), n) };
    all.iter().position(|b| *b == c as u8).map_or(null_mut(), |i| unsafe { s.cast::<u8>().add(i) }.cast_mut().cast())
}

fn found(s: *const c_char, at: Option<usize>) -> *mut c_char {
    at.map_or(null_mut(), |i| s.wrapping_add(i).cast_mut())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strchr(s: *const c_char, c: c_int) -> *mut c_char {
    let all = unsafe { bytes(s, usize::MAX) };
    found(s, if c as u8 == 0 { Some(all.len()) } else { all.iter().position(|b| *b == c as u8) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strrchr(s: *const c_char, c: c_int) -> *mut c_char {
    let all = unsafe { bytes(s, usize::MAX) };
    found(s, if c as u8 == 0 { Some(all.len()) } else { all.iter().rposition(|b| *b == c as u8) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strncmp(a: *const c_char, b: *const c_char, n: usize) -> c_int {
    unsafe { bytes(a, n).cmp(bytes(b, n)) as c_int }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strcmp(a: *const c_char, b: *const c_char) -> c_int {
    unsafe { dbbrowser_strncmp(a, b, usize::MAX) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strspn(s: *const c_char, set: *const c_char) -> usize {
    let (all, set) = unsafe { (bytes(s, usize::MAX), bytes(set, usize::MAX)) };
    all.iter().take_while(|b| set.contains(b)).count()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dbbrowser_strcspn(s: *const c_char, set: *const c_char) -> usize {
    let (all, set) = unsafe { (bytes(s, usize::MAX), bytes(set, usize::MAX)) };
    all.iter().take_while(|b| !set.contains(b)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keeps_what_is_in_it() {
        unsafe {
            let p = dbbrowser_malloc(5);
            p.cast::<[u8; 5]>().write(*b"hello");
            let p = dbbrowser_realloc(p, 100_000);
            assert_eq!(p.cast::<[u8; 5]>().read(), *b"hello");
            assert_eq!(p as usize % HEAD, 0);
            dbbrowser_free(p);
            dbbrowser_free(null_mut());
            assert!(dbbrowser_malloc(usize::MAX).is_null());
        }
    }

    #[test]
    fn days_of_the_year() {
        assert_eq!([(2024, 1, 1), (2024, 12, 31), (2100, 3, 1), (2000, 3, 1)].map(|(y, m, d)| day_of_year(y, m, d)), [0, 365, 59, 60]);
    }

    #[test]
    fn texts() {
        let (a, b, set) = (c"abcabc".as_ptr(), c"abd".as_ptr(), c"ab".as_ptr());
        unsafe {
            assert_eq!((dbbrowser_strlen(a), dbbrowser_strspn(a, set), dbbrowser_strcspn(a, c"c".as_ptr())), (6, 2, 2));
            assert!(dbbrowser_strcmp(a, b) < 0 && dbbrowser_strcmp(b, a) > 0 && dbbrowser_strncmp(a, b, 2) == 0);
            assert_eq!(dbbrowser_strchr(a, b'b'.into()), a.add(1).cast_mut());
            assert_eq!(dbbrowser_strrchr(a, b'b'.into()), a.add(4).cast_mut());
            assert_eq!(dbbrowser_strchr(a, 0), a.add(6).cast_mut());
            assert!(dbbrowser_strchr(a, b'x'.into()).is_null() && dbbrowser_memchr(a.cast(), b'c'.into(), 2).is_null());
        }
    }
}
