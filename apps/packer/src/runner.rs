//! Apps that are made from a script. Such an app holds this program and the script: this program
//! sees at its start that it is in the app of a script, and gives it to `basic` or `wasm`.

use std::path::Path;

use archive::app::{App, PROGRAMS};
use rt::app::AppFile;

const BASIC: &str = "main.bas";
const WASM: &str = "main.wasm";
/// Starts a program of WebAssembly from the window of a Terminal, which only starts BASIC.
const START: &str = ".start.bas";
/// Where the files of such apps are, each in a folder of its own.
const FOLDER: &str = "/home/.script-apps";

/// What the first script of an app is called in it.
pub fn name_for(script: &str) -> &'static str {
    if script.to_ascii_lowercase().ends_with(".wasm") { WASM } else { BASIC }
}

/// This program for every processor, out of the app file that it came in.
pub fn programs() -> Result<Vec<(String, Vec<u8>)>, String> {
    let alone = "a script needs the program in the app file of App Packer, and this one did not come from an app file";
    let path = rt::app::program_file(0).filter(|p| archive::app::stem(p).is_some()).ok_or(alone)?;
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let app = App::open(&file[..]).map_err(|e| e.to_string())?;
    let one = |a: &str| {
        let part = app.part(&format!("{PROGRAMS}{a}")).ok_or(alone)?;
        Ok((a.to_owned(), app.read(&file[..], part, archive::app::MAX_PROGRAM).map_err(|e| e.to_string())?))
    };
    pkg::ARCHES.into_iter().map(one).collect()
}

/// Runs the script that this app was made from, if it was. Returns how it ended.
pub fn run() -> Option<i32> {
    let app = rt::app::own()?;
    let main = [BASIC, WASM].into_iter().find(|n| app.files().any(|f| f == *n))?;
    let manifest = pkg::parse_app(&app.manifest()?).ok()?;
    Some(start(&app, &manifest.name, main).unwrap_or_else(|e| {
        rt::log(&format!("{}: {e}", manifest.name));
        eprintln!("{}: {e}", manifest.name);
        1
    }))
}

/// Puts the files of an app into its folder. What the script has made there stays.
fn unpack(folder: &Path, files: impl Iterator<Item = (String, Vec<u8>)>) -> Result<(), String> {
    for (name, data) in files {
        let path = folder.join(name);
        if std::fs::read(&path).is_ok_and(|old| old == data) {
            continue;
        }
        let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        made.and_then(|()| std::fs::write(&path, data)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn start(app: &AppFile, name: &str, main: &str) -> Result<i32, String> {
    let folder = format!("{FOLDER}/{name}");
    let files = app.files().map(|n| Ok((n.to_owned(), app.file(n).map_err(|e| format!("{n}: {e}"))?))).collect::<Result<Vec<_>, String>>()?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("{folder}: {e}"))?;
    unpack(Path::new(&folder), files.into_iter())?;
    let failed = |e: isize| rt::abi::err::name(e).to_owned();
    if !rt::pty::is_terminal(0) {
        let file = if main == WASM {
            let line = format!("SHELL \"wasm -d . ./{WASM}\"\n");
            unpack(Path::new(&folder), std::iter::once((START.to_owned(), line.into_bytes())))?;
            START
        } else {
            main
        };
        rt::log(&format!("{name}: starts {main} in a Terminal"));
        return rt::proc::spawn("terminal", &["--run", &format!("{folder}/{file}")]).map(|_| 0).map_err(failed);
    }
    let given = rt::args();
    let mut args: Vec<&str> = if main == WASM { vec!["-d", ".", WASM] } else { vec![BASIC] };
    args.extend(given.iter().map(String::as_str));
    // The keyboard belongs to one program at a time.
    let own = rt::proc::getpid();
    let front = rt::pty::foreground(0) == Ok(own);
    let child = rt::proc::spawn_ex(if main == WASM { "/sys/apps/wasm" } else { "/sys/apps/basic" }, &args, &folder, [0, 1, 2]).map_err(failed)?;
    if front {
        _ = rt::pty::set_foreground(0, child);
    }
    let code = rt::proc::wait(child).map_err(failed);
    if front {
        _ = rt::pty::set_foreground(0, own);
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_put_in_place_and_others_stay() {
        let folder = std::env::temp_dir().join(format!("packer-unpack-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("scores"), "9").unwrap();
        let files = |t: &str| vec![("main.bas".to_owned(), t.as_bytes().to_vec()), ("a/b".into(), b"x".to_vec())].into_iter();
        unpack(&folder, files("one")).unwrap();
        unpack(&folder, files("two")).unwrap();
        assert_eq!(std::fs::read(folder.join("main.bas")).unwrap(), b"two");
        assert_eq!(std::fs::read(folder.join("scores")).unwrap(), b"9");
        assert!(unpack(&folder, vec![("a".to_owned(), vec![])].into_iter()).is_err(), "a folder is in the way");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_first_script_has_one_name() {
        assert_eq!([name_for("Game.WASM"), name_for("x.bas"), name_for("X.BAS")], [WASM, BASIC, BASIC]);
    }
}
