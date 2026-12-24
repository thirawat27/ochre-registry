//! What a chart shows of its cells.

use crate::book::{Book, Chart, ChartKind};
use crate::calc::Calc;
use crate::format::{Format, Speaks};
use crate::place::{Area, Place, at};
use crate::value::Value;

/// More would not be seen.
const POINTS: u32 = 400;
const SERIES: u32 = 8;

/// The parts of the area of a chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The cells with the names of the points.
    pub labels: Option<Area>,
    /// Each row of numbers with the cell that has its name.
    pub series: Vec<(Option<Place>, Area)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub labels: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
    /// How numbers are written.
    pub format: Format,
}

/// Finds names and numbers in an area. A first row and a first column without numbers are names.
pub fn layout(sheet: &crate::book::Sheet, calc: &Calc, area: Area) -> Layout {
    let used = sheet.used();
    let a = area.common(&used).unwrap_or(Area::one(area.from));
    let is_number = |p: Place| matches!(calc.value(sheet, p), Value::Number(_)) && !sheet.style(p).format.kind.is_date();
    let row_of_names = a.rows() > 1 && (a.from.col..=a.to.col).take(64).skip(usize::from(a.columns() > 1)).all(|c| !is_number(at(a.from.row, c)));
    let first = a.from.row + u32::from(row_of_names);
    let column_of_names = a.columns() > 1 && (first..=a.to.row).take(64).all(|r| !is_number(at(r, a.from.col)));
    let left = a.from.col + u32::from(column_of_names);
    // One row of numbers is a series too.
    if first == a.to.row && a.to.col > left {
        let labels = row_of_names.then(|| Area::new(at(a.from.row, left), at(a.from.row, a.to.col)));
        let series = vec![(column_of_names.then(|| at(first, a.from.col)), Area::new(at(first, left), at(first, a.to.col.min(left + POINTS - 1))))];
        return Layout { labels, series };
    }
    let last = a.to.row.min(first + POINTS - 1);
    let labels = column_of_names.then(|| Area::new(at(first, a.from.col), at(last, a.from.col)));
    let series = (left..=a.to.col).take(SERIES as usize).map(|c| (row_of_names.then(|| at(a.from.row, c)), Area::new(at(first, c), at(last, c)))).collect();
    Layout { labels, series }
}

pub fn data(book: &Book, sheet: u32, calc: &Calc, chart: &Chart, s: Speaks) -> Data {
    let Some(sheet) = book.by_id(sheet) else { return Data::default() };
    let l = layout(sheet, calc, chart.area);
    let shown = |p: Place| sheet.style(p).format.show(&calc.value(sheet, p), 11, s);
    let places = |a: &Area| {
        let a = *a;
        (a.from.row..=a.to.row).flat_map(move |r| (a.from.col..=a.to.col).map(move |c| at(r, c)))
    };
    let mut out = Data { format: l.series.first().map(|(_, a)| sheet.style(a.from).format).unwrap_or_default(), ..Data::default() };
    let number = |p: Place| if let Value::Number(n) = calc.value(sheet, p) { n } else { 0.0 };
    for (name, a) in &l.series {
        out.series.push((name.map(shown).unwrap_or_default(), places(a).map(number).collect()));
        if chart.kind == ChartKind::Pie {
            break;
        }
    }
    let n = out.series.first().map_or(0, |(_, v)| v.len());
    out.labels = match &l.labels {
        Some(a) => places(a).map(shown).take(n).collect(),
        None => (1..=n).map(|i| i.to_string()).collect(),
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Speaks = Speaks { thai: false, era: false };

    fn of(cells: &[(&str, &str)], area: &str, kind: ChartKind) -> Data {
        let mut book = Book::new("a");
        for (p, t) in cells {
            book.write(0, Place::parse(p).expect("a place"), t, S).expect("a cell");
        }
        let mut calc = Calc::default();
        calc.update(&book, 0.0, S);
        let chart = Chart { kind, area: Area::parse(area).expect("an area"), title: String::new(), rect: [0.0; 4] };
        data(&book, 0, &calc, &chart, S)
    }

    const TABLE: [(&str, &str); 8] = [("B1", "Rice"), ("C1", "Tea"), ("A2", "Jan"), ("A3", "Feb"), ("B2", "1"), ("B3", "=B2+1"), ("C2", "3"), ("C3", "x")];

    #[test]
    fn names_are_found() {
        let d = of(&TABLE, "A1:C3", ChartKind::Bar);
        assert_eq!(d.labels, ["Jan", "Feb"]);
        assert_eq!(d.series, [("Rice".into(), vec![1.0, 2.0]), ("Tea".into(), vec![3.0, 0.0])]);
        assert_eq!(of(&TABLE, "A:C", ChartKind::Bar), d, "whole columns end where the table ends");
        assert_eq!(of(&TABLE, "A1:C3", ChartKind::Pie).series.len(), 1);
    }

    #[test]
    fn numbers_alone_are_enough() {
        let d = of(&[("A1", "5"), ("A2", "6")], "A1:A2", ChartKind::Line);
        assert_eq!((d.labels, d.series), (vec!["1".into(), "2".into()], vec![(String::new(), vec![5.0, 6.0])]));
        let d = of(&[("A1", "Jan"), ("B1", "Feb"), ("A2", "5"), ("B2", "6")], "A1:B2", ChartKind::Line);
        assert_eq!((d.labels, d.series), (vec!["Jan".into(), "Feb".into()], vec![(String::new(), vec![5.0, 6.0])]));
        assert_eq!(of(&[], "C3:F9", ChartKind::Pie).series.len(), 1);
        let d = of(&[("A1", "1/12/2026"), ("A2", "2/12/2026"), ("B1", "4"), ("B2", "5")], "A1:B2", ChartKind::Line);
        assert_eq!(d.labels, ["1/12/2026", "2/12/2026"], "dates are names");
    }
}
