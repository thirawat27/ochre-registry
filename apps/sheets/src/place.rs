//! Places in a sheet: cells, areas, and how they are written (`B3`, `A1:C9`, `A:A`).

/// As many as a file in the format .xlsx can have.
pub const ROWS: u32 = 1 << 20;
pub const COLUMNS: u32 = 1 << 14;

/// A cell, counted from zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub row: u32,
    pub col: u32,
}

pub const fn at(row: u32, col: u32) -> Place {
    Place { row, col }
}

impl Place {
    /// The place some rows and columns away, if it is on the sheet.
    pub fn moved(self, rows: i64, cols: i64) -> Option<Place> {
        let (row, col) = (i64::from(self.row) + rows, i64::from(self.col) + cols);
        ((0..i64::from(ROWS)).contains(&row) && (0..i64::from(COLUMNS)).contains(&col)).then_some(at(row as u32, col as u32))
    }

    /// The same, but it stops at the edges.
    pub fn pushed(self, rows: i64, cols: i64) -> Place {
        let to = |v: u32, by: i64, most: u32| (i64::from(v) + by).clamp(0, i64::from(most) - 1) as u32;
        at(to(self.row, rows, ROWS), to(self.col, cols, COLUMNS))
    }

    /// `B3`
    pub fn name(self) -> String {
        format!("{}{}", column_name(self.col), self.row + 1)
    }

    /// Reads `B3` or `$b$3`.
    pub fn parse(text: &str) -> Option<Place> {
        let r = Reference::parse(text)?;
        Some(r.place)
    }
}

/// `A`, `Z`, `AA`
pub fn column_name(mut col: u32) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    letters.iter().rev().map(|b| char::from(*b)).collect()
}

pub fn column_of(name: &str) -> Option<u32> {
    if name.is_empty() || name.len() > 3 || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let n = name.bytes().fold(0u32, |n, b| n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1);
    Some(n - 1).filter(|c| *c < COLUMNS)
}

/// A place in a formula. What is fixed with `$` stays when the formula is copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub place: Place,
    pub fixed_row: bool,
    pub fixed_col: bool,
}

impl Reference {
    pub fn parse(text: &str) -> Option<Self> {
        let (fixed_col, rest) = text.strip_prefix('$').map_or((false, text), |r| (true, r));
        let digits = rest.find(|c: char| !c.is_ascii_alphabetic())?;
        let col = column_of(&rest[..digits])?;
        let (fixed_row, number) = rest[digits..].strip_prefix('$').map_or((false, &rest[digits..]), |r| (true, r));
        if number.is_empty() || number.len() > 7 || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let row = number.parse::<u32>().ok()?.checked_sub(1).filter(|r| *r < ROWS)?;
        Some(Self { place: at(row, col), fixed_row, fixed_col })
    }

    pub fn column(&self) -> String {
        format!("{}{}", if self.fixed_col { "$" } else { "" }, column_name(self.place.col))
    }

    pub fn row(&self) -> String {
        format!("{}{}", if self.fixed_row { "$" } else { "" }, self.place.row + 1)
    }

    pub fn name(&self) -> String {
        self.column() + &self.row()
    }

    /// As it is in a formula that is copied that far.
    pub fn copied(&self, rows: i64, cols: i64) -> Option<Self> {
        let place = self.place.moved(if self.fixed_row { 0 } else { rows }, if self.fixed_col { 0 } else { cols })?;
        Some(Self { place, ..*self })
    }
}

/// Cells from one corner to the other, both with it. The first is never behind the last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Area {
    pub from: Place,
    pub to: Place,
}

impl Area {
    pub fn new(a: Place, b: Place) -> Self {
        Self { from: at(a.row.min(b.row), a.col.min(b.col)), to: at(a.row.max(b.row), a.col.max(b.col)) }
    }

    pub fn one(p: Place) -> Self {
        Self { from: p, to: p }
    }

    pub fn all() -> Self {
        Self { from: at(0, 0), to: at(ROWS - 1, COLUMNS - 1) }
    }

    pub fn rows(&self) -> u32 {
        self.to.row - self.from.row + 1
    }

    pub fn columns(&self) -> u32 {
        self.to.col - self.from.col + 1
    }

    pub fn count(&self) -> u64 {
        u64::from(self.rows()) * u64::from(self.columns())
    }

    pub fn is_one(&self) -> bool {
        self.from == self.to
    }

    pub fn has(&self, p: Place) -> bool {
        (self.from.row..=self.to.row).contains(&p.row) && (self.from.col..=self.to.col).contains(&p.col)
    }

    pub fn common(&self, o: &Area) -> Option<Area> {
        let (from, to) = (at(self.from.row.max(o.from.row), self.from.col.max(o.from.col)), at(self.to.row.min(o.to.row), self.to.col.min(o.to.col)));
        (from.row <= to.row && from.col <= to.col).then_some(Area { from, to })
    }

    pub fn with(&self, o: &Area) -> Area {
        Area { from: at(self.from.row.min(o.from.row), self.from.col.min(o.from.col)), to: at(self.to.row.max(o.to.row), self.to.col.max(o.to.col)) }
    }

    /// Whether it has all rows, so that it is a choice of columns.
    pub fn is_columns(&self) -> bool {
        self.from.row == 0 && self.to.row == ROWS - 1
    }

    pub fn is_rows(&self) -> bool {
        self.from.col == 0 && self.to.col == COLUMNS - 1
    }

    /// `A1:C9`, `A:C`, `1:9` or `B3`
    pub fn name(&self) -> String {
        match () {
            () if self.is_one() => self.from.name(),
            () if self.is_columns() => format!("{}:{}", column_name(self.from.col), column_name(self.to.col)),
            () if self.is_rows() => format!("{}:{}", self.from.row + 1, self.to.row + 1),
            () => format!("{}:{}", self.from.name(), self.to.name()),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let Some((a, b)) = text.split_once(':') else { return Place::parse(text).map(Self::one) };
        if let (Some(a), Some(b)) = (Place::parse(a), Place::parse(b)) {
            return Some(Self::new(a, b));
        }
        let (a, b) = (a.trim_start_matches('$'), b.trim_start_matches('$'));
        if let (Some(a), Some(b)) = (column_of(a), column_of(b)) {
            return Some(Self::new(at(0, a), at(ROWS - 1, b)));
        }
        let row = |t: &str| t.parse::<u32>().ok()?.checked_sub(1).filter(|r| *r < ROWS);
        Some(Self::new(at(row(a)?, 0), at(row(b)?, COLUMNS - 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_have_names() {
        for (col, name) in [(0, "A"), (25, "Z"), (26, "AA"), (51, "AZ"), (701, "ZZ"), (702, "AAA"), (COLUMNS - 1, "XFD")] {
            assert_eq!((column_name(col).as_str(), column_of(name)), (name, Some(col)));
        }
        assert_eq!((column_of("XFE"), column_of(""), column_of("A1"), column_of("AAAA")), (None, None, None, None));
    }

    #[test]
    fn places_are_read() {
        assert_eq!(Place::parse("b3"), Some(at(2, 1)));
        let r = Reference::parse("$C$10").expect("a place");
        assert_eq!((r.place, r.fixed_row, r.fixed_col, r.name().as_str()), (at(9, 2), true, true, "$C$10"));
        for wrong in ["", "A", "3", "A0", "A1048577", "ก1", "A-1", "A1 ", "$", "A$", "LOG10X"] {
            assert_eq!(Place::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn fixed_places_stay() {
        let copied = |t: &str| Reference::parse(t).and_then(|r| r.copied(2, 1)).map(|r| r.name());
        assert_eq!(["A1", "$A1", "A$1", "$A$1"].map(copied), ["B3", "$A3", "B$1", "$A$1"].map(|t| Some(t.into())));
        assert_eq!(Reference::parse("A1").and_then(|r| r.copied(-1, 0)), None);
    }

    #[test]
    fn areas_have_names() {
        for name in ["B3", "A1:C9", "A:C", "2:9"] {
            assert_eq!(Area::parse(name).map(|a| a.name()).as_deref(), Some(name));
        }
        assert_eq!(Area::parse("C9:A1").map(|a| a.name()).as_deref(), Some("A1:C9"));
        assert_eq!((Area::parse("A:3"), Area::parse(":"), Area::parse("0:1")), (None, None, None));
    }
}
