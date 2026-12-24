//! Makes an app file (`.oapp`) of a project: what it is called, its icon, the program as BASIC in
//! `files/app.bas`, and its files. It has no program for a processor, so it runs on all of them:
//! the BASIC of the system starts it. See `docs/BASIC.md` of Ochre-OS.

use std::fs;

use archive::NewEntry;
use archive::app::{FILES, ICON, MANIFEST};

use crate::model::{Kind, Project};
use crate::{basic, icon};

pub const PROGRAM: &str = "app.bas";
/// What the registry takes.
const MAX_FILE: usize = 64 << 20;

/// Whether this names a file beside the project and nothing elsewhere.
pub fn is_plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && !name.contains(['/', '\\', ':']) && !name.contains(char::is_control) && name != PROGRAM
}

/// Whether an app can be called this.
pub fn is_name(name: &str) -> bool {
    pkg::check_name(name).is_ok()
}

/// The files that the app needs, once each.
pub fn files(p: &Project) -> Vec<String> {
    let pictures = p.parts().filter(|p| p.kind == Kind::Picture).map(|p| p.file.trim_start_matches("app:").to_owned());
    let mut all: Vec<String> = pictures.chain(p.files.iter().cloned()).filter(|f| is_plain(f)).collect();
    all.sort();
    all.dedup();
    all
}

pub fn manifest(p: &Project) -> Result<pkg::Manifest, String> {
    let line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let or = |a: &str, b: &str| if a.trim().is_empty() { line(b) } else { line(a) };
    let thai = |t: &str| Some(line(t)).filter(|t| !t.is_empty());
    let m = pkg::Manifest {
        name: p.name.clone(),
        version: pkg::Version::parse(&p.version).map_err(|e| e.to_string())?,
        arch: pkg::ANY_ARCH.into(),
        title: or(&p.title.en, &p.title.th),
        title_th: thai(&p.title.th),
        summary: or(&p.summary.en, &p.summary.th),
        summary_th: thai(&p.summary.th),
        category: p.category.clone(),
        opens: Vec::new(),
    };
    // Read as the system reads it.
    pkg::parse_app(&m.to_text()).map_err(|e| e.to_string())
}

/// The app file. `folder` is where the project is.
pub fn package(p: &Project, folder: &str) -> Result<Vec<u8>, String> {
    let made = basic::make(p);
    if !made.problems.is_empty() {
        return Err(alovira::tr("Something in the design is not finished. The list below shows it.").into());
    }
    let mut parts = vec![(MANIFEST.to_owned(), manifest(p)?.to_text().into_bytes()), (ICON.to_owned(), icon::png(&p.icon)), (format!("{FILES}{PROGRAM}"), made.text.into_bytes())];
    let mut size = 0;
    for name in files(p) {
        let path = format!("{folder}/{name}");
        size += fs::metadata(&path).map_err(|e| format!("{name}: {e}"))?.len() as usize;
        if size > MAX_FILE {
            return Err(alovira::tr("The files are too large for an app.").into());
        }
        parts.push((format!("{FILES}{name}"), fs::read(&path).map_err(|e| format!("{name}: {e}"))?));
    }
    let items: Vec<NewEntry> = parts.iter().map(|(name, data)| NewEntry { name, data, is_dir: false, mtime: 0, mode: 0o644 }).collect();
    let file = archive::write_zip(&items).map_err(|e| e.to_string())?;
    if file.len() > MAX_FILE { Err(alovira::tr("The files are too large for an app.").into()) } else { Ok(file) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Both, Part, Step};
    use crate::steps::What;
    use archive::app::App;

    #[test]
    fn an_app_file_has_all_that_the_system_wants() {
        let folder = std::env::temp_dir().join(format!("appstudio-make-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("cat.png"), b"not really").unwrap();
        let mut p = Project { title: Both::new("Two\nlines", "สอง"), ..Project::default() };
        p.pages[0].parts.push(Part { file: "cat.png".into(), ..Part::new(Kind::Picture, "cat".into()) });
        p.files = vec!["cat.png".into()];
        let folder_name = folder.to_string_lossy().into_owned();
        let file = package(&p, &folder_name).unwrap();
        let app = App::open(&file[..]).unwrap();
        let read = |n: &str| app.read(&file[..], app.part(n).unwrap(), 1 << 20).unwrap();
        let m = pkg::parse_app(&String::from_utf8(read(MANIFEST)).unwrap()).unwrap();
        assert_eq!((m.title.as_str(), m.title_th.as_deref(), m.arch.as_str()), ("Two lines", Some("สอง"), pkg::ANY_ARCH));
        assert_eq!(read("files/app.bas"), basic::make(&p).text.into_bytes());
        assert_eq!(read("files/cat.png"), b"not really");
        assert!(image::decode_png(&read(ICON)).is_ok());
        assert_eq!((app.parts.len(), app.processors().count()), (4, 0));

        p.files.push("gone.txt".into());
        assert!(package(&p, &folder_name).unwrap_err().starts_with("gone.txt"));
        p.files.pop();
        p.starts.push(Step::new(What::Leave, &[]));
        assert!(package(&p, &folder_name).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_files_beside_the_project_are_taken() {
        for bad in ["", "../x", "/etc/passwd", ".hidden", "a\\b", "c:x", "app.bas", "a\nb"] {
            assert!(!is_plain(bad), "{bad}");
        }
        assert!(is_plain("my picture.png"));
    }
}
