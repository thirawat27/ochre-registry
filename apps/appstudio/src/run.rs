//! Runs the app that is being made in a process of its own, so that whatever it does cannot stop
//! the studio, and collects what it writes. The work is done by the parts of Code Editor.

use std::path::Path;

use codeedit::run::{News, Output, Running, Start};

/// The BASIC of the system.
pub const PROGRAM: &str = "basic";

pub struct Run {
    /// Nothing once it has ended.
    running: Option<Running>,
    output: Output,
    ended: Option<i32>,
    /// The program that runs, which is deleted at the end.
    file: String,
    pub stopped: bool,
}

impl Run {
    /// Writes the program beside the project, where its files are, and starts it or only looks for
    /// mistakes. `file` is its whole path.
    pub fn start(file: &str, text: &str, only_check: bool) -> Result<Self, String> {
        let (folder, name) = file.rsplit_once('/').unwrap_or((".", file));
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(file, text)).map_err(|e| format!("{file}: {e}"))?;
        let mut run = Self { running: None, output: Output::default(), ended: None, file: file.into(), stopped: false };
        let mut args = vec![name.to_owned()];
        if only_check {
            args.insert(0, "--check".into());
        }
        // If that fails, the file goes with `run`.
        run.running = Some(Running::start(&Start { program: PROGRAM, args, folder: Path::new(folder).to_owned() })?);
        Ok(run)
    }

    /// Takes in what it wrote since the last time.
    pub fn hear(&mut self) {
        let Some(r) = &mut self.running else { return };
        for news in r.news.try_iter().take(64) {
            match news {
                News::Wrote(b) => self.output.feed(&b),
                News::Ended(code) => {
                    r.is_over = true;
                    self.ended = Some(code.unwrap_or(-1));
                }
            }
        }
        if r.is_over {
            self.running = None;
        }
    }

    pub fn stop(&mut self) {
        if let Some(r) = &self.running {
            r.stop();
            self.stopped = true;
        }
    }

    /// The result of the program, once it has ended.
    pub fn ended(&self) -> Option<i32> {
        self.ended
    }

    pub fn text(&self) -> String {
        self.output.text()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.running = None;
        _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_start_leaves_no_file() {
        let folder = std::env::temp_dir().join(format!("appstudio-run-{}", std::process::id()));
        let file = format!("{}/.a.run.bas", folder.to_string_lossy().replace('\\', "/"));
        // There is no kernel here that could start it.
        assert!(Run::start(&file, "PRINT 1", false).is_err());
        assert!(folder.is_dir() && !Path::new(&file).exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
