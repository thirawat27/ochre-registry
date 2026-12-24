//! The apps that come along to look at and to change.

use crate::file;
use crate::model::Project;

const ALL: [&str; 6] = [
    include_str!("examples/counter.appstudio"),
    include_str!("examples/todo.appstudio"),
    include_str!("examples/tip.appstudio"),
    include_str!("examples/quiz.appstudio"),
    include_str!("examples/stopwatch.appstudio"),
    include_str!("examples/weather.appstudio"),
];

pub fn all() -> Vec<Project> {
    ALL.iter().filter_map(|t| file::read(t).ok()).map(|r| r.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{basic, make};

    #[test]
    fn examples_are_whole() {
        for t in ALL {
            let (p, notes) = file::read(t).unwrap();
            assert_eq!((notes, basic::make(&p).problems), (vec![], vec![]), "{}", p.name);
            // Saving one writes the same file.
            assert_eq!(file::read(&file::write(&p)).unwrap(), (p.clone(), vec![]));
            assert!(make::package(&p, "").is_ok());
            for page in &p.pages {
                for (i, a) in page.parts.iter().enumerate().filter(|a| !a.1.kind.is_hidden()) {
                    assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= p.width && a.y + a.h <= p.height, "{} {}", p.name, a.name);
                    for b in page.parts[..i].iter().filter(|b| !b.kind.is_hidden()) {
                        assert!(a.x >= b.x + b.w || b.x >= a.x + a.w || a.y >= b.y + b.h || b.y >= a.y + a.h, "{}: {} {}", p.name, a.name, b.name);
                    }
                }
            }
        }
        assert_eq!(all().len(), ALL.len());
    }
}
