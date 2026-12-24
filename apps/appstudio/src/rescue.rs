//! Keeps what is not saved in a file of its own, so that nothing is lost when the studio or the
//! computer stops. The next studio finds it there.

use std::fs;

use crate::file;
use crate::model::Project;
use crate::work::Work;

const FOLDER: &str = "/home/.appstudio";
/// Seconds between two writings.
const PAUSE: f64 = 2.0;

#[derive(Default)]
pub struct Rescue {
    /// What is in the file, and when it was written.
    written: Option<Project>,
    at: f64,
    /// Only this studio writes there.
    file: Option<String>,
}

/// Something that was not saved.
pub struct Lost {
    pub project: Project,
    /// Where it was opened from.
    pub path: Option<String>,
    file: String,
}

impl Lost {
    pub fn forget(&self) {
        _ = fs::remove_file(&self.file);
        _ = fs::remove_file(place_file(&self.file));
    }
}

/// The file beside it that says where the project was.
fn place_file(file: &str) -> String {
    format!("{file}.path")
}

/// A name that nothing has yet. An earlier studio may have had the same number, and what it left
/// has to stay.
fn free(folder: &str, pid: u32) -> String {
    (1..).map(|n| format!("{folder}/{pid}-{n}.{}", file::ENDING)).find(|p| !fs::exists(p).unwrap_or(false)).unwrap_or_default()
}

impl Rescue {
    /// Call it in every frame.
    pub fn follow(&mut self, work: &Work, now: f64, is_open: bool) {
        if !is_open || !work.is_changed() {
            if self.written.is_some() {
                self.end();
            }
        } else if now - self.at >= PAUSE && self.written.as_ref() != Some(&work.project) {
            self.at = now;
            let file = self.file.get_or_insert_with(|| free(FOLDER, rt::proc::getpid()));
            keep(file, &work.project, work.path.as_deref());
            self.written = Some(work.project.clone());
        }
    }

    /// Everything is saved, or is not wanted.
    pub fn end(&mut self) {
        self.written = None;
        if let Some(file) = self.file.take() {
            _ = fs::remove_file(&file);
            _ = fs::remove_file(place_file(&file));
        }
    }
}

fn keep(file: &str, p: &Project, path: Option<&str>) {
    // If this fails there is nothing better to do, and saving will tell why.
    _ = file::save(&place_file(file), path.unwrap_or("").as_bytes());
    _ = file::save(file, file::write(p).as_bytes());
}

/// What studios have left that no longer run.
pub fn lost() -> Vec<Lost> {
    let running: Vec<u32> = rt::proc::ps().iter().filter(|p| p.pid != rt::proc::getpid()).map(|p| p.pid).collect();
    lost_in(FOLDER, &running)
}

fn lost_in(folder: &str, running: &[u32]) -> Vec<Lost> {
    let mut all = Vec::new();
    for e in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_suffix(&format!(".{}", file::ENDING)).and_then(|n| n.split('-').next()?.parse::<u32>().ok()) else { continue };
        let file = format!("{folder}/{name}");
        if running.contains(&pid) {
            continue;
        }
        if let Ok((project, _)) = file::load(&file) {
            let path = fs::read_to_string(place_file(&file)).ok().filter(|p| !p.is_empty());
            all.push(Lost { project, path, file });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_saved_is_found_again() {
        let folder = std::env::temp_dir().join(format!("appstudio-rescue-{}", std::process::id())).to_string_lossy().replace('\\', "/");
        let p = Project { name: "half-done".into(), ..Project::default() };
        keep(&format!("{folder}/12-1.appstudio"), &p, Some("/home/a.appstudio"));
        keep(&format!("{folder}/13-1.appstudio"), &p, None);
        keep(&format!("{folder}/14-1.appstudio"), &p, None);
        fs::write(format!("{folder}/15-1.appstudio"), "nothing of ours").unwrap();
        assert_eq!((free(&folder, 12), free(&folder, 2)), (format!("{folder}/12-2.appstudio"), format!("{folder}/2-1.appstudio")));
        let mut found = lost_in(&folder, &[14]);
        found.sort_by_key(|l| l.path.is_none());
        assert_eq!(
            found.iter().map(|l| (l.project.name.as_str(), l.path.as_deref())).collect::<Vec<_>>(),
            [("half-done", Some("/home/a.appstudio")), ("half-done", None)]
        );
        found.iter().for_each(Lost::forget);
        assert_eq!((lost_in(&folder, &[14]).len(), lost_in(&folder, &[]).len()), (0, 1));
        fs::remove_dir_all(&folder).unwrap();
    }
}
