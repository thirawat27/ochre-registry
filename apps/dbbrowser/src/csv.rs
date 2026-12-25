//! Tables as text with commas (RFC 4180).

use std::io::{self, BufRead, Write};

/// Longer fields are a sign of a quote that is not closed.
const LONGEST: usize = 64 << 20;

/// Writes a row.
pub fn write_row<S: AsRef<str>>(out: &mut dyn Write, fields: impl IntoIterator<Item = S>) -> io::Result<()> {
    let mut alone = 0;
    for (i, f) in fields.into_iter().enumerate() {
        let f = f.as_ref();
        if i > 0 {
            out.write_all(b",")?;
        }
        let quoted = f.contains([',', '"', '\n', '\r', ';', '\t']) || f.starts_with(' ') || f.ends_with(' ');
        if quoted {
            write!(out, "\"{}\"", f.replace('"', "\"\""))?;
        } else {
            out.write_all(f.as_bytes())?;
        }
        alone = if i == 0 && f.is_empty() { 1 } else { 0 };
    }
    // An empty line would be no row.
    out.write_all(if alone == 1 { b"\"\"\r\n" } else { b"\r\n" })
}

/// Reads rows one after the other.
pub struct Rows<R> {
    from: R,
    /// Between fields.
    mark: u8,
    /// The line that is read, for messages.
    pub line: usize,
}

impl<R: BufRead> Rows<R> {
    /// Finds out what stands between fields: a comma, a semicolon or a tab.
    pub fn new(mut from: R) -> io::Result<Self> {
        let seen = from.fill_buf()?;
        let skip = if seen.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
        let (mut counts, mut quoted) = ([0usize; 3], false);
        for b in &seen[skip..] {
            match b {
                b'"' => quoted = !quoted,
                b'\n' if !quoted => break,
                b',' if !quoted => counts[0] += 1,
                b';' if !quoted => counts[1] += 1,
                b'\t' if !quoted => counts[2] += 1,
                _ => {}
            }
        }
        let best = (0..3).rev().max_by_key(|i| counts[*i]).unwrap_or(0);
        from.consume(skip);
        Ok(Self { from, mark: b",;\t"[best], line: 0 })
    }

    /// The next row, or nothing at the end. Empty lines are no rows.
    pub fn next(&mut self) -> Result<Option<Vec<String>>, String> {
        loop {
            let (mut fields, mut field, mut quoted, mut was_quoted, mut any) = (Vec::new(), Vec::new(), false, false, false);
            let mut line = Vec::new();
            loop {
                line.clear();
                let n = self.from.read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
                if n == 0 {
                    if quoted {
                        return Err(format!("line {}: a quote is not closed", self.line));
                    }
                    if !any {
                        return Ok(None);
                    }
                    break;
                }
                self.line += 1;
                any = true;
                let mut i = 0;
                while i < line.len() {
                    let b = line[i];
                    i += 1;
                    if quoted {
                        if b != b'"' {
                            field.push(b);
                        } else if line.get(i) == Some(&b'"') {
                            field.push(b'"');
                            i += 1;
                        } else {
                            quoted = false;
                        }
                    } else if b == b'"' && field.is_empty() && !was_quoted {
                        (quoted, was_quoted) = (true, true);
                    } else if b == self.mark {
                        fields.push(std::mem::take(&mut field));
                        was_quoted = false;
                    } else if b != b'\n' && !(b == b'\r' && matches!(line.get(i), Some(b'\n') | None)) {
                        field.push(b);
                    }
                }
                if field.len() > LONGEST {
                    return Err(format!("line {}: a field is too long", self.line));
                }
                if !quoted {
                    break;
                }
            }
            if fields.is_empty() && field.is_empty() && !was_quoted {
                continue;
            }
            fields.push(field);
            let text = |f: Vec<u8>| String::from_utf8(f).map_err(|_| format!("line {}: it is not UTF-8", self.line));
            return fields.into_iter().map(text).collect::<Result<_, _>>().map(Some);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &[u8]) -> Result<Vec<Vec<String>>, String> {
        let mut r = Rows::new(text).unwrap();
        let mut all = Vec::new();
        while let Some(row) = r.next()? {
            all.push(row);
        }
        Ok(all)
    }

    #[test]
    fn what_is_written_can_be_read() {
        let rows = [vec!["a,b", "say \"hi\"", "two\nlines\r\n"], vec!["", "", ""], vec!["ไทย", " x ", ";"], vec![""], vec!["", "b"]];
        let mut out = Vec::new();
        for r in &rows {
            write_row(&mut out, r).unwrap();
        }
        assert_eq!(read(&out).unwrap(), rows);
    }

    #[test]
    fn other_marks_and_ends() {
        assert_eq!(read(b"\xef\xbb\xbfa;b\n1,5;2").unwrap(), [["a", "b"], ["1,5", "2"]]);
        assert_eq!(read(b"a\tb\r\n\r\n1\t2\r\n").unwrap(), [["a", "b"], ["1", "2"]]);
        assert_eq!(read(b"x \"y\",z").unwrap(), [["x \"y\"", "z"]]);
        assert!(read(b"").unwrap().is_empty() && read(b"\n\n").unwrap().is_empty());
    }

    #[test]
    fn damage_is_named() {
        assert_eq!(read(b"a,b\n\"open,2\n3").unwrap_err(), "line 3: a quote is not closed");
        assert_eq!(read(b"a\n\xff\xfe\n").unwrap_err(), "line 2: it is not UTF-8");
    }
}
