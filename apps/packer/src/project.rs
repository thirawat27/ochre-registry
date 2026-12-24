//! The folder of an app that is being made.

use std::path::{Path, PathBuf};

use archive::app::{FILES, ICON, MANIFEST, PROGRAMS};
use pkg::Manifest;

use crate::rules::{Contents, MAX_FILE};
use crate::runner;

/// More files are not looked at.
const MOST_FILES: usize = 4000;
const DEEPEST: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Relative to the folder, with `/`.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub folder: PathBuf,
    /// Processors and the programs for them.
    pub programs: Vec<(String, Item)>,
    /// Files of BASIC and WebAssembly that could be started.
    pub scripts: Vec<Item>,
    /// What is in `files/`, by the names there.
    pub files: Vec<Item>,
    /// Everything else, which a script may need.
    pub others: Vec<Item>,
    pub icon: Option<PathBuf>,
    /// What the file `PACKAGE` says, or why it cannot be read.
    pub manifest: Option<Result<Manifest, String>>,
    /// There were more files than are taken.
    pub too_many: bool,
}

/// The processor of a program that is a file in the folder.
fn processor(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(64).read_to_end(&mut head).ok()?;
    pkg::ARCHES.into_iter().find(|a| pkg::is_program_for(&head, a))
}

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

impl Project {
    pub fn read(folder: &Path) -> Result<Self, String> {
        let mut p = Self { folder: folder.into(), ..Self::default() };
        let mut all = Vec::new();
        p.walk(folder, "", 0, &mut all).map_err(|e| e.to_string())?;
        all.sort_by(|a, b| a.name.cmp(&b.name));
        for i in all {
            let small = i.name.to_ascii_lowercase();
            if i.name == MANIFEST {
                p.manifest = Some(manifest(&i.path));
            } else if i.name == ICON {
                p.icon = Some(i.path);
            } else if let Some(rest) = i.name.strip_prefix(FILES) {
                p.files.push(Item { name: rest.into(), ..i });
            } else if let Some(arch) = i.name.strip_prefix(PROGRAMS) {
                p.programs.push((arch.into(), i));
            } else if ending(&small) == "oapp" {
                // An app that was made here before.
            } else if ["bas", "wasm"].contains(&ending(&small)) && !i.name.contains('/') {
                p.scripts.push(i);
            } else if let Some(arch) = processor(&i.path).filter(|a| !p.programs.iter().any(|(b, _)| a == b)) {
                p.programs.push((arch.into(), i));
            } else {
                p.others.push(i);
            }
        }
        // The one that is most likely the beginning comes first.
        p.scripts.sort_by_key(|i| !matches!(i.name.rsplit_once('.').map(|(n, _)| n), Some("main")));
        Ok(p)
    }

    fn walk(&mut self, folder: &Path, before: &str, depth: usize, all: &mut Vec<Item>) -> std::io::Result<()> {
        for e in std::fs::read_dir(folder)? {
            let e = e?;
            let Ok(name) = e.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            // Links are not followed: they could lead out of the folder, or round in a circle.
            let kind = e.file_type()?;
            if kind.is_dir() && depth < DEEPEST {
                self.walk(&e.path(), &format!("{before}{name}/"), depth + 1, all)?;
            } else if kind.is_file() {
                if all.len() >= MOST_FILES {
                    self.too_many = true;
                    return Ok(());
                }
                all.push(Item { name: format!("{before}{name}"), path: e.path(), size: e.metadata()?.len() });
            }
        }
        Ok(())
    }

    pub fn is_script(&self) -> bool {
        self.programs.is_empty() && !self.scripts.is_empty()
    }

    /// What goes into the app. `script` is the one that is started, if there are only scripts, and
    /// `all` takes everything else in the folder along.
    pub fn contents(&self, manifest: Manifest, script: usize, all: bool) -> Result<Contents, String> {
        let mut total = 0;
        let mut get = |i: &Item| {
            let data = std::fs::read(&i.path).map_err(|e| format!("{}: {e}", i.name))?;
            total += data.len() as u64;
            // Packed it may be smaller, but no text is so large.
            if total > 4 * MAX_FILE { Err("the files are too large together".to_owned()) } else { Ok(data) }
        };
        let mut files = self.files.iter().map(|i| Ok((i.name.clone(), get(i)?))).collect::<Result<Vec<_>, String>>()?;
        let mut programs = self.programs.iter().map(|(a, i)| Ok((a.clone(), get(i)?))).collect::<Result<Vec<_>, String>>()?;
        if programs.is_empty() {
            let Some(main) = self.scripts.get(script) else {
                return Err("there is no program in the folder".into());
            };
            programs = runner::programs()?;
            let name = runner::name_for(&main.name);
            let mut more = vec![(name.to_owned(), get(main)?)];
            let rest = self.scripts.iter().enumerate().filter(|(i, _)| *i != script).map(|(_, s)| s);
            for i in rest.chain(self.others.iter()).filter(|_| all) {
                more.push((i.name.clone(), get(i)?));
            }
            // What is in `files/` wins: somebody put it there on purpose.
            more.retain(|(n, _)| n == name || !files.iter().any(|(f, _)| f == n));
            files.retain(|(n, _)| n != name);
            files.extend(more);
        }
        files.sort();
        files.dedup_by(|a, b| a.0 == b.0);
        let icon = self.icon.as_ref().map(std::fs::read).transpose().map_err(|e| format!("{ICON}: {e}"))?;
        Ok(Contents { manifest, programs, icon, files })
    }
}

fn manifest(path: &Path) -> Result<Manifest, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8".to_owned())?;
    pkg::parse_app(&text).map_err(|e| e.to_string())
}

/// What the user fills in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub name: String,
    pub version: String,
    pub title: String,
    pub title_th: String,
    pub summary: String,
    pub summary_th: String,
    pub category: usize,
    pub opens: String,
}

/// What is wrong with the form. Texts are English, for `tr`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Faults {
    pub name: Option<&'static str>,
    pub version: Option<&'static str>,
    pub title: Option<&'static str>,
    pub summary: Option<&'static str>,
    pub opens: Option<&'static str>,
}

impl Faults {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

impl Form {
    pub fn from(m: &Manifest) -> Self {
        Self {
            name: m.name.clone(),
            version: m.version.to_string(),
            title: m.title.clone(),
            title_th: m.title_th.clone().unwrap_or_default(),
            summary: m.summary.clone(),
            summary_th: m.summary_th.clone().unwrap_or_default(),
            category: pkg::CATEGORIES.iter().position(|c| *c == m.category).unwrap_or(0),
            opens: m.opens.join(" "),
        }
    }

    /// A beginning for a folder that has no `PACKAGE`.
    pub fn for_folder(folder: &str) -> Self {
        let mut name: String = folder.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' }).collect();
        while name.contains("--") {
            name = name.replace("--", "-");
        }
        let name: String = name.trim_start_matches(|c: char| !c.is_ascii_lowercase()).chars().take(pkg::MAX_NAME).collect();
        let name = name.trim_end_matches('-').to_owned();
        let mut title = name.replace('-', " ");
        if let Some(first) = title.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        Self { name, version: "0.1.0".into(), title, category: pkg::CATEGORIES.len() - 1, ..Self::default() }
    }

    pub fn faults(&self, taken: bool) -> Faults {
        let endings = self.endings();
        let good = |e: &String| (1..=10).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        Faults {
            name: if pkg::check_name(self.name.trim()).is_err() {
                Some("Small letters, digits and -, a letter first")
            } else if taken {
                Some("A program of the system has this name")
            } else {
                None
            },
            version: pkg::Version::parse(self.version.trim()).is_err().then_some("One to four numbers with dots, such as 1.2.0"),
            title: self.title.trim().is_empty().then_some("The app needs a title"),
            summary: self.summary.trim().is_empty().then_some("Say in one line what it does"),
            opens: (endings.len() > 32 || !endings.iter().all(good)).then_some("Endings of files with blanks between them, such as: txt csv"),
        }
    }

    fn endings(&self) -> Vec<String> {
        self.opens.split([' ', ',']).filter(|e| !e.is_empty()).map(|e| e.trim_start_matches('.').to_lowercase()).collect()
    }

    pub fn manifest(&self) -> Result<Manifest, String> {
        let some = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        let m = Manifest {
            name: self.name.trim().into(),
            version: pkg::Version::parse(self.version.trim()).map_err(|e| e.to_string())?,
            arch: pkg::ANY_ARCH.into(),
            title: self.title.trim().into(),
            title_th: some(&self.title_th),
            summary: self.summary.trim().into(),
            summary_th: some(&self.summary_th),
            category: pkg::CATEGORIES.get(self.category).copied().unwrap_or("other").into(),
            opens: self.endings(),
        };
        pkg::parse_app(&m.to_text()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{self, tests::elf, tests::png};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[(&str, &[u8])]) -> Self {
            let f = Self(std::env::temp_dir().join(format!("packer-{name}-{}", std::process::id())));
            for (n, data) in files {
                let path = f.0.join(n);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, data).unwrap();
            }
            f
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const TEXT: &[u8] = b"name: hi\nversion: 1.2\ntitle: Hi\nsummary: Says hi\ncategory: games\n";

    #[test]
    fn a_folder_with_programs_becomes_an_app() {
        let (x, a) = (elf("x86_64"), elf("aarch64"));
        let icon = png(64, 64);
        let f = Folder::new(
            "programs",
            &[("PACKAGE", TEXT), ("icon.png", &icon), ("bin/x86_64", &x), ("hi-arm", &a), ("files/a/b.txt", b"b"), ("readme.md", b"r"), (".git/x", b"")],
        );
        let p = Project::read(&f.0).unwrap();
        assert_eq!(p.programs.iter().map(|(a, i)| (a.as_str(), i.name.as_str())).collect::<Vec<_>>(), [("x86_64", "bin/x86_64"), ("aarch64", "hi-arm")]);
        assert_eq!((p.files.len(), p.others.len(), p.is_script()), (1, 1, false));
        let m = p.manifest.clone().unwrap().unwrap();
        let file = rules::write(&p.contents(m.clone(), 0, true).unwrap()).unwrap();
        assert_eq!(rules::check(&file).unwrap(), m);
        let app = archive::app::App::open(&file[..]).unwrap();
        assert!(app.part("files/a/b.txt").is_some() && app.part("files/readme.md").is_none());
    }

    #[test]
    fn scripts_need_the_program_of_the_packer() {
        let f = Folder::new("scripts", &[("a.bas", b"PRINT 1"), ("main.bas", b"PRINT 2"), ("lib/b.bas", b""), ("old-1.oapp", b"")]);
        let p = Project::read(&f.0).unwrap();
        assert_eq!(p.scripts.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["main.bas", "a.bas"]);
        assert_eq!((p.is_script(), p.others.len(), p.manifest.is_none()), (true, 1, true));
        // A test did not come from an app file.
        assert!(p.contents(pkg::parse_app(std::str::from_utf8(TEXT).unwrap()).unwrap(), 0, true).is_err());
    }

    #[test]
    fn a_folder_with_nothing_or_nonsense_says_so() {
        let f = Folder::new("nothing", &[("PACKAGE", b"name hi"), ("x.txt", b"")]);
        let p = Project::read(&f.0).unwrap();
        assert!(p.manifest.clone().unwrap().is_err());
        assert!(p.contents(pkg::parse_app(std::str::from_utf8(TEXT).unwrap()).unwrap(), 0, false).err().unwrap().contains("no program"));
        assert!(Project::read(&f.0.join("not there")).is_err());
    }

    #[test]
    fn a_form_begins_with_the_name_of_the_folder() {
        let names = ["My Game!", "2048", "ภาษาไทย", "--x--y--", "Tool_2"].map(|f| Form::for_folder(f).name);
        assert_eq!(names, ["my-game", "", "", "x-y", "tool-2"]);
        assert_eq!(Form::for_folder("my-game").title, "My game");
    }

    #[test]
    fn a_form_tells_what_is_wrong_where_it_is() {
        let mut f = Form { summary: "Does it".into(), opens: ".TXT, csv".into(), ..Form::for_folder("tool") };
        assert!(!f.faults(false).any());
        let m = f.manifest().unwrap();
        assert_eq!((m.opens.clone(), m.category.as_str(), m.title_th.is_none()), (vec!["txt".to_owned(), "csv".into()], "other", true));
        assert_eq!(Form { opens: "txt csv".into(), ..f.clone() }, Form::from(&m));
        assert!(f.faults(true).name.is_some());
        (f.name, f.version, f.title, f.summary, f.opens) = ("Bad".into(), "1.x".into(), " ".into(), "".into(), "a/b".into());
        let e = f.faults(false);
        assert!(e.name.is_some() && e.version.is_some() && e.title.is_some() && e.summary.is_some() && e.opens.is_some());
        assert!(f.manifest().is_err());
    }
}
