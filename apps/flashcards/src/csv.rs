//! Tables as text: one card a line, front and back beside each other.

/// Splits a text into rows of fields. Commas, semicolons or tabs stand between the fields, and
/// quotes around those that hold one of these, a quote or a new line.
pub fn rows(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let between = separator(text);
    let (mut all, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut letters) = (false, text.chars().peekable());
    while let Some(c) = letters.next() {
        match c {
            '"' if quoted => {
                if letters.next_if_eq(&'"').is_some() {
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            c if quoted => field.push(c),
            '"' if field.is_empty() => quoted = true,
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                all.push(std::mem::take(&mut row));
            }
            c if c == between => row.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        all.push(row);
    }
    all
}

/// The sign that stands most often in the first line, outside of quotes.
fn separator(text: &str) -> char {
    let mut quoted = false;
    let mut counts = [('\t', 0), (';', 0), (',', 0)];
    for c in text.lines().next().unwrap_or_default().chars() {
        quoted ^= c == '"';
        if !quoted {
            counts.iter_mut().filter(|n| n.0 == c).for_each(|n| n.1 += 1);
        }
    }
    counts.into_iter().max_by_key(|n| n.1).map_or(',', |n| n.0)
}

/// The cards of a text. A first line with the names of the columns is left out.
pub fn cards(text: &str) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = rows(text)
        .into_iter()
        .map(|r| {
            let mut fields = r.into_iter().map(|f| f.trim().to_owned());
            (fields.next().unwrap_or_default(), fields.next().unwrap_or_default())
        })
        .filter(|c| !c.0.is_empty() && !c.1.is_empty())
        .collect();
    if all.first().is_some_and(|(a, b)| a.eq_ignore_ascii_case("front") && b.eq_ignore_ascii_case("back")) {
        all.remove(0);
    }
    all
}

pub fn write<'a>(all: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let quote = |s: &str| if s.contains(['"', ',', ';', '\t', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() };
    let mut out = String::from("front,back\n");
    for (a, b) in all {
        out += &format!("{},{}\n", quote(a), quote(b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn it_reads_what_it_wrote() {
        let all = [("a", "b"), ("one, two", "say \"hi\""), ("two\nlines", "ก;ข"), ("x\ty", " z")];
        let text = write(all.into_iter());
        assert!(text.starts_with("front,back\na,b\n\"one, two\",\"say \"\"hi\"\"\"\n"));
        let again = cards(&text);
        assert_eq!(again, [pair("a", "b"), pair("one, two", "say \"hi\""), pair("two\nlines", "ก;ข"), pair("x\ty", "z")]);
    }

    #[test]
    fn other_programs_use_other_signs() {
        for text in ["dog;หมา\r\ncat;แมว\r\n", "dog\tหมา\ncat\tแมว", "\u{feff}Front,Back,Tag\ndog,หมา,x\n\ncat , แมว ,y\nonly one\n,\n"]
        {
            assert_eq!(cards(text), [pair("dog", "หมา"), pair("cat", "แมว")], "{text:?}");
        }
        assert!(cards("").is_empty() && cards("\n\n").is_empty());
        assert_eq!(cards("a,\"never closed\nb"), [pair("a", "never closed\nb")]);
        assert_eq!(cards("5\" nail,ตะปู"), [pair("5\" nail", "ตะปู")]);
    }
}
