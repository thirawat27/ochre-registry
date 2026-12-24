//! What an app file has to be like. These are the rules by which `ochre pack` and the registry
//! check one (`tools/ochre/src/appfile.rs` in the source of Ochre).

use archive::NewEntry;
use archive::app::{App, ENDING, FILES, ICON, MANIFEST, MAX_PROGRAM, PROGRAMS};
use pkg::Manifest;

pub const MAX_FILE: u64 = 64 << 20;
/// The program of an app in BASIC, which the system runs on every processor.
pub const BASIC: &str = "files/app.bas";

/// What is in an app file, before it is one.
#[derive(Clone)]
pub struct Contents {
    pub manifest: Manifest,
    /// Processors and the programs for them.
    pub programs: Vec<(String, Vec<u8>)>,
    pub icon: Option<Vec<u8>>,
    /// Names below `files/`.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Makes the file, if [`check`] has nothing against it.
pub fn write(c: &Contents) -> Result<Vec<u8>, String> {
    let text = c.manifest.to_text().into_bytes();
    let mut parts: Vec<(String, &[u8], u32)> = vec![(MANIFEST.into(), &text, 0o644)];
    parts.extend(c.icon.iter().map(|i| (ICON.into(), i.as_slice(), 0o644)));
    parts.extend(c.programs.iter().map(|(a, p)| (format!("{PROGRAMS}{a}"), p.as_slice(), 0o755)));
    parts.extend(c.files.iter().map(|(n, d)| (format!("{FILES}{n}"), d.as_slice(), 0o644)));
    let items: Vec<NewEntry> = parts.iter().map(|(name, data, mode)| NewEntry { name, data, is_dir: false, mtime: 0, mode: *mode }).collect();
    let file = archive::write_zip(&items).map_err(|e| e.to_string())?;
    check(&file)?;
    Ok(file)
}

/// The sides of a PNG picture.
pub fn png_size(icon: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| icon.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    if icon.starts_with(b"\x89PNG\r\n\x1a\n") { side(16).zip(side(20)) } else { None }
}

pub fn check_icon(icon: &[u8]) -> Result<(), String> {
    match png_size(icon) {
        _ if icon.len() as u64 > pkg::MAX_ICON => Err(format!("{ICON} is larger than {} MB", pkg::MAX_ICON >> 20)),
        Some((w, h)) if w == h && (32..=512).contains(&w) => Ok(()),
        _ => Err(format!("{ICON} has to be a square PNG picture of 32 to 512 pixels")),
    }
}

/// Reads all of an app file and looks for everything that would not work later.
pub fn check(file: &[u8]) -> Result<Manifest, String> {
    if file.len() as u64 > MAX_FILE {
        return Err(format!("the file is larger than {} MB", MAX_FILE >> 20));
    }
    let app = App::open(file).map_err(|e| e.to_string())?;
    let read = |name: &str, limit: u64| match app.part(name) {
        Some(p) => app.read(file, p, limit).map(Some).map_err(|e| format!("{name}: {e}")),
        None => Ok(None),
    };
    let text = read(MANIFEST, 16 << 10)?.ok_or(format!("there is no {MANIFEST} in it"))?;
    let manifest = pkg::parse_app(&String::from_utf8(text).map_err(|_| format!("{MANIFEST} is not UTF-8"))?).map_err(|e| format!("{MANIFEST}: {e}"))?;
    if let Some(icon) = read(ICON, pkg::MAX_ICON)? {
        check_icon(&icon)?;
    }
    if app.processors().next().is_none() && app.part(BASIC).is_none() {
        return Err(format!("there is no program in it ({PROGRAMS}x86_64, {PROGRAMS}aarch64, or {BASIC})"));
    }
    let mut total = 0u64;
    for p in &app.parts {
        total = total.saturating_add(p.size);
        if total > 4 * MAX_PROGRAM {
            return Err("it is too large when unpacked".into());
        }
        if let Some(arch) = p.name.strip_prefix(PROGRAMS) {
            let program = read(&p.name, MAX_PROGRAM)?.unwrap_or_default();
            if !pkg::is_program_for(&program, arch) {
                return Err(format!("{} is not a program for {arch} (a static ELF file)", p.name));
            }
        } else if p.name.starts_with(FILES) {
            read(&p.name, 4 * MAX_PROGRAM)?;
        } else if p.name != MANIFEST && p.name != ICON {
            return Err(format!("{} does not belong there: files for the program go to {FILES}", p.name));
        }
    }
    Ok(manifest)
}

/// The name of the file in a release: `paint-1.2.0.oapp`.
pub fn file_name(m: &Manifest) -> String {
    format!("{}-{}.{ENDING}", m.name, m.version)
}

/// Names that no app from outside may have: those of the programs of this system, and two that the
/// App Store uses.
pub fn is_taken(name: &str) -> bool {
    ["ochre", "sources"].contains(&name) || std::fs::metadata(format!("/sys/apps/{name}")).is_ok()
}

/// The repository in what the user typed or pasted: `owner/repo`.
pub fn repository(text: &str) -> Option<String> {
    let t = text.trim();
    let repo = t.strip_prefix("https://github.com/").or_else(|| t.strip_prefix("github.com/")).unwrap_or(t).trim_end_matches('/');
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let good = |p: &str| !p.is_empty() && p.len() <= 100 && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let (owner, name) = repo.split_once('/')?;
    (good(owner) && good(name)).then(|| repo.into())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The smallest file that counts as a program.
    pub fn elf(arch: &str) -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..6].copy_from_slice(b"\x7fELF\x02\x01");
        e[16] = 2;
        e[18] = if arch == "x86_64" { 62 } else { 183 };
        e
    }

    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        p.extend(w.to_be_bytes());
        p.extend(h.to_be_bytes());
        p
    }

    pub fn sample() -> Contents {
        Contents {
            manifest: pkg::parse_app("name: hi\nversion: 1.2\ntitle: Hi\nsummary: Says hi\ncategory: games\n").unwrap(),
            programs: pkg::ARCHES.map(|a| (a.to_owned(), elf(a))).into(),
            icon: Some(png(128, 128)),
            files: vec![("levels/1.txt".into(), b"wall".to_vec())],
        }
    }

    #[test]
    fn a_file_holds_what_was_put_in() {
        let c = sample();
        let file = write(&c).unwrap();
        assert_eq!(check(&file).unwrap(), c.manifest);
        assert_eq!(file_name(&c.manifest), "hi-1.2.oapp");
        assert_eq!(write(&c).unwrap(), file, "the same things make the same file");
    }

    #[test]
    fn mistakes_are_named() {
        let with = |f: &dyn Fn(&mut Contents)| {
            let mut c = sample();
            f(&mut c);
            write(&c).unwrap_err()
        };
        assert!(with(&|c| c.programs.clear()).contains("no program"));
        assert!(with(&|c| c.programs[0].1 = elf("aarch64")).contains("bin/x86_64 is not a program"));
        assert!(with(&|c| c.programs[0].0 = "z80".into()).contains("bin/z80 is not a program"));
        assert!(with(&|c| c.icon = Some(png(20, 20))).contains("square PNG"));
        assert!(with(&|c| c.icon = Some(png(64, 65))).contains("square PNG"));
        assert!(with(&|c| c.icon = Some(b"GIF".to_vec())).contains("square PNG"));
        assert!(with(&|c| c.manifest.name = "Bad Name".into()).contains("PACKAGE"));
        assert!(with(&|c| c.files.push(("../x".into(), vec![]))).contains("unsafe"));
        assert!(check(b"something else").is_err() && check(b"").is_err());
    }

    #[test]
    fn no_damage_makes_it_panic_or_pass_unseen() {
        let file = write(&sample()).unwrap();
        for end in 0..file.len() {
            assert!(check(&file[..end]).is_err(), "cut off at {end}");
        }
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 0x55;
            // Some bytes, such as dates, mean nothing. What is read then is still right.
            if let Ok(m) = check(&bad) {
                assert_eq!(m, sample().manifest, "byte {i}");
            }
        }
    }

    #[test]
    fn repositories_are_read_as_the_registry_does() {
        for good in ["me/app", " https://github.com/me/app/ ", "https://github.com/me/app.git", "github.com/me/app"] {
            assert_eq!(repository(good).as_deref(), Some("me/app"), "{good}");
        }
        for bad in ["", "me", "me/", "/app", "me/app/tree/main", "https://example.com/me/app", "me/a b", ".me/app", "me/../x"] {
            assert_eq!(repository(bad), None, "{bad}");
        }
    }
}
