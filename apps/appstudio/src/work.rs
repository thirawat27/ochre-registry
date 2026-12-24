//! The project that is open: its file, what was changed, and the way back.

use crate::file;
use crate::model::Project;

/// Changes that can be taken back.
const MOST: usize = 200;
/// What is written or moved without a longer pause is one change.
const PAUSE: f64 = 0.6;

#[derive(Default)]
pub struct Work {
    pub project: Project,
    pub path: Option<String>,
    /// As it is in the file.
    saved: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// The last state that the way back knows.
    settled: Project,
    /// The state of the last frame, and since when.
    seen: (Project, f64),
}

impl Work {
    pub fn new(project: Project, path: Option<String>) -> Self {
        Self { saved: project.clone(), settled: project.clone(), seen: (project.clone(), 0.0), project, path, undo: Vec::new(), redo: Vec::new() }
    }

    /// What is in the file is something else.
    pub fn forget_saved(&mut self) {
        self.saved = Project { name: String::new(), pages: Vec::new(), ..Project::default() };
    }

    pub fn is_changed(&self) -> bool {
        self.project != self.saved
    }

    /// Call it in every frame. `holds` while the pointer is down. Returns whether it has to be
    /// asked again soon.
    pub fn follow(&mut self, now: f64, holds: bool) -> bool {
        if self.project != self.seen.0 {
            self.seen = (self.project.clone(), now);
            self.redo.clear();
        }
        let waits = design(&self.seen.0) != design(&self.settled);
        if waits && !holds && now - self.seen.1 >= PAUSE {
            self.settle();
            return false;
        }
        waits
    }

    /// Makes everything until now one change.
    pub fn settle(&mut self) {
        if design(&self.project) != design(&self.settled) {
            self.undo.push(std::mem::replace(&mut self.settled, self.project.clone()));
            if self.undo.len() > MOST {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.seen.0.clone_from(&self.project);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || design(&self.project) != design(&self.settled)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.settle();
        if let Some(p) = self.undo.pop() {
            let was = self.go(p);
            self.redo.push(was);
        }
    }

    pub fn redo(&mut self) {
        if let Some(p) = self.redo.pop() {
            let was = self.go(p);
            self.undo.push(was);
        }
    }

    /// Takes another design. The code has a way back of its own, so it stays.
    fn go(&mut self, mut p: Project) -> Project {
        p.own.clone_from(&self.project.own);
        p.program.clone_from(&self.project.program);
        let was = std::mem::replace(&mut self.project, p);
        self.settled.clone_from(&self.project);
        self.seen.0.clone_from(&self.project);
        was
    }

    /// The folder of the project, or the one in which it would be.
    pub fn folder(&self) -> &str {
        self.path.as_deref().and_then(|p| p.rsplit_once('/')).map_or(file::FOLDER, |f| f.0)
    }

    pub fn save(&mut self, path: &str) -> Result<(), String> {
        file::save(path, file::write(&self.project).as_bytes())?;
        (self.saved, self.path) = (self.project.clone(), Some(path.into()));
        Ok(())
    }
}

/// Compares two projects without their code.
fn design(p: &Project) -> impl PartialEq + '_ {
    ((&p.name, &p.title, &p.summary, &p.version, &p.category, &p.icon), (p.width, p.height, p.tabs, &p.values, &p.pages, &p.files, &p.starts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_ends_a_change() {
        let mut w = Work::new(Project::default(), None);
        for (t, width) in [(1.0, 410), (1.1, 420), (1.2, 430)] {
            w.project.width = width;
            assert!(w.follow(t, true));
        }
        assert!(!w.follow(2.0, false));
        w.project.width = 500;
        w.follow(2.1, false);
        w.undo();
        assert_eq!((w.project.width, w.can_undo(), w.can_redo()), (430, true, true));
        w.undo();
        assert_eq!((w.project.width, w.can_undo(), w.is_changed()), (400, false, false));
        w.redo();
        w.redo();
        w.redo();
        assert_eq!((w.project.width, w.can_redo()), (500, false));
        w.undo();
        w.project.height = 200;
        w.follow(5.0, false);
        assert!(!w.can_redo());
    }

    #[test]
    fn the_code_does_not_go_back_with_the_design() {
        let mut w = Work::new(Project::default(), None);
        w.project.width = 500;
        w.settle();
        w.project.own = "SUB a\nEND SUB\n".into();
        assert!(!w.follow(9.0, false) && w.is_changed());
        w.undo();
        assert_eq!((w.project.width, w.project.own.as_str()), (400, "SUB a\nEND SUB\n"));
    }
}
