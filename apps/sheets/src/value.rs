//! What a cell can be: a number, a text, true or false, nothing, or a fault.

use std::cmp::Ordering;
use std::sync::Arc;

/// Why there is no value. The names are those that other programs show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Divided,
    Value,
    Reference,
    Name,
    Missing,
    Number,
    Nothing,
    /// The formula needs its own value.
    Circle,
    /// There was more to calculate than one can wait for.
    TooMuch,
}

impl Fault {
    pub const ALL: [Fault; 9] =
        [Self::Divided, Self::Value, Self::Reference, Self::Name, Self::Missing, Self::Number, Self::Nothing, Self::Circle, Self::TooMuch];

    pub fn name(self) -> &'static str {
        match self {
            Self::Divided => "#DIV/0!",
            Self::Value => "#VALUE!",
            Self::Reference => "#REF!",
            Self::Name => "#NAME?",
            Self::Missing => "#N/A",
            Self::Number => "#NUM!",
            Self::Nothing => "#NULL!",
            Self::Circle => "#CIRCLE!",
            Self::TooMuch => "#LIMIT!",
        }
    }

    /// What it means, to be translated.
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Divided => "Something is divided by zero.",
            Self::Value => "A value has the wrong kind, such as a text where a number is needed.",
            Self::Reference => "The formula refers to a cell that is not there.",
            Self::Name => "There is no function or name like this.",
            Self::Missing => "What the formula looks for was not found.",
            Self::Number => "The number cannot be calculated or is too large.",
            Self::Nothing => "The areas have no cell in common.",
            Self::Circle => "The formula needs its own value.",
            Self::TooMuch => "This is too much to calculate.",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name))
    }

    /// Whether other programs know it.
    pub fn is_common(self) -> bool {
        !matches!(self, Self::Circle | Self::TooMuch)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Arc<str>),
    Truth(bool),
    Fault(Fault),
}

impl From<f64> for Value {
    /// What is no number is a fault.
    fn from(n: f64) -> Self {
        // There is no negative zero in a sheet.
        if n.is_finite() { Self::Number(n + 0.0) } else { Self::Fault(Fault::Number) }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Self::Truth(b)
    }
}

impl From<&str> for Value {
    fn from(t: &str) -> Self {
        Self::Text(t.into())
    }
}

impl From<String> for Value {
    fn from(t: String) -> Self {
        Self::Text(t.into())
    }
}

impl From<Fault> for Value {
    fn from(f: Fault) -> Self {
        Self::Fault(f)
    }
}

impl<T: Into<Value>> From<Result<T, Fault>> for Value {
    fn from(r: Result<T, Fault>) -> Self {
        r.map_or_else(Self::Fault, Into::into)
    }
}

impl Value {
    /// The number for a calculation. A text counts when it reads like a number.
    pub fn number(&self) -> Result<f64, Fault> {
        match self {
            Self::Empty => Ok(0.0),
            Self::Number(n) => Ok(*n),
            Self::Truth(b) => Ok(f64::from(u8::from(*b))),
            Self::Text(t) => match crate::format::read(t, crate::format::Speaks::default()).0 {
                Self::Number(n) => Ok(n),
                _ => Err(Fault::Value),
            },
            Self::Fault(f) => Err(*f),
        }
    }

    pub fn truth(&self) -> Result<bool, Fault> {
        match self {
            Self::Empty => Ok(false),
            Self::Number(n) => Ok(*n != 0.0),
            Self::Truth(b) => Ok(*b),
            Self::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
            Self::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
            Self::Text(_) => Err(Fault::Value),
            Self::Fault(f) => Err(*f),
        }
    }

    /// The text for a formula such as `&`.
    pub fn text(&self) -> Result<Arc<str>, Fault> {
        match self {
            Self::Empty => Ok("".into()),
            Self::Text(t) => Ok(t.clone()),
            Self::Fault(f) => Err(*f),
            _ => Ok(self.plain().into()),
        }
    }

    /// The value as it is written without a format.
    pub fn plain(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Number(n) => crate::format::general(*n, 15),
            Self::Text(t) => t.to_string(),
            Self::Truth(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Self::Fault(f) => f.name().into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Number(_) => 0,
            Self::Text(_) => 1,
            Self::Truth(_) => 2,
            Self::Fault(_) => 3,
            Self::Empty => 4,
        }
    }

    /// Which comes first in a sorted list: numbers, texts, false and true, faults, and at the end
    /// what is empty. Texts do not tell capital letters apart.
    pub fn order(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => compare_texts(a, b),
            (Self::Truth(a), Self::Truth(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }

    /// The order for `<` and `=`, where nothing is like zero or a text without letters.
    pub fn compare(&self, other: &Value) -> Ordering {
        let like = |v: &Value| match v {
            Self::Text(_) => Self::Text("".into()),
            Self::Truth(_) => Self::Truth(false),
            _ => Self::Number(0.0),
        };
        match (self, other) {
            (Self::Empty, _) => like(other).order(other),
            (_, Self::Empty) => self.order(&like(self)),
            (Self::Number(a), Self::Number(b)) if near(*a, *b) => Ordering::Equal,
            _ => self.order(other),
        }
    }
}

/// Whether two numbers are the same in all digits that are shown: 0.1 + 0.2 is 0.3.
pub fn near(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= a.abs().max(b.abs()) * 5e-16 * 2.0
}

/// Compares texts as people do: without capital letters, and in Thai a vowel that is written before
/// its consonant counts after it.
pub fn compare_texts(a: &str, b: &str) -> Ordering {
    letters(a).cmp(letters(b)).then_with(|| marks(a).cmp(marks(b)))
}

fn is_leading(c: char) -> bool {
    ('\u{0e40}'..='\u{0e44}').contains(&c)
}

/// Signs for tones and silent letters. They only count between words that are the same otherwise.
fn is_tone(c: char) -> bool {
    ('\u{0e47}'..='\u{0e4e}').contains(&c)
}

fn marks(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|c| is_tone(*c))
}

fn letters(text: &str) -> impl Iterator<Item = char> {
    let mut all = text.chars().filter(|c| !is_tone(*c)).peekable();
    let mut held = None;
    std::iter::from_fn(move || {
        if let Some(c) = held.take() {
            return Some(c);
        }
        let c = all.next()?;
        if is_leading(c)
            && let Some(next) = all.next_if(|n| ('\u{0e01}'..='\u{0e2e}').contains(n))
        {
            held = Some(c);
            return Some(next);
        }
        Some(c)
    })
    .flat_map(char::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_turn_into_each_other() {
        let t = |t: &str| Value::from(t);
        assert_eq!((t(" 12.5 ").number(), t("50%").number(), t("x").number()), (Ok(12.5), Ok(0.5), Err(Fault::Value)));
        assert_eq!((Value::Empty.number(), Value::Truth(true).number()), (Ok(0.0), Ok(1.0)));
        assert_eq!((t("True").truth(), Value::Number(2.0).truth(), t("x").truth()), (Ok(true), Ok(true), Err(Fault::Value)));
        assert_eq!(Value::from(f64::NAN), Value::Fault(Fault::Number));
        assert_eq!(Value::from(-0.0).plain(), "0");
        for f in Fault::ALL {
            assert_eq!(Fault::parse(f.name()), Some(f));
        }
    }

    #[test]
    fn values_have_an_order() {
        let mut all = [Value::Empty, true.into(), "b".into(), 2.0.into(), "A".into(), 1.0.into()];
        all.sort_by(Value::order);
        assert_eq!(all, [1.0.into(), 2.0.into(), "A".into(), "b".into(), true.into(), Value::Empty]);
        assert_eq!(Value::Empty.compare(&0.0.into()), Ordering::Equal);
        assert_eq!(Value::Empty.compare(&"".into()), Ordering::Equal);
        assert_eq!(Value::Number(0.1 + 0.2).compare(&0.3.into()), Ordering::Equal);
        assert_eq!(Value::from("ABC").compare(&"abc".into()), Ordering::Equal);
        assert_ne!(Value::Number(1e-20).compare(&0.0.into()), Ordering::Equal);
    }

    #[test]
    fn thai_words_are_in_the_order_of_a_dictionary() {
        let mut all = ["แมว", "ไก่", "กา", "เกาะ", "ข้าว", "ขาว", "เขา"];
        all.sort_by(|a, b| compare_texts(a, b));
        assert_eq!(all, ["กา", "เกาะ", "ไก่", "ขาว", "ข้าว", "เขา", "แมว"]);
    }
}
