//! What it does without a window, for scripts and tests.

use std::fs;

use crate::{basic, file, make, steps};

const USAGE: &str = "usage: appstudio [PROJECT.appstudio]
       appstudio --code PROJECT              the program in BASIC
       appstudio --check PROJECT             only looks for mistakes
       appstudio --make PROJECT OUT.oapp     makes the app file
       appstudio --example NAME OUT          writes an example: counter, my-tasks, tip, quiz,
                                             lap-timer, weather-now";

/// The place of a problem in the design, in words.
pub fn place(p: &crate::model::Project, x: &basic::Problem) -> String {
    let mut path: Vec<String> = x.path.iter().map(|(other, i)| format!("{}{}", if *other { "else " } else { "" }, i + 1)).collect();
    path.insert(0, basic::event_sub(p, x.place));
    path.join(" / ")
}

/// Runs it with these arguments, or `None` if a window is wanted. Gives the result.
pub fn run(args: &[&str]) -> Option<i32> {
    let load = |path: &str| {
        let (p, notes) = file::load(path)?;
        for n in notes {
            eprintln!("{path}: not understood: line {n}");
        }
        Ok::<_, String>(p)
    };
    let code = |path: &str| {
        let p = load(path)?;
        let made = basic::make(&p);
        for x in &made.problems {
            eprintln!("{path}: {}: {} {}", place(&p, x), x.wrong.text, x.wrong.word);
        }
        if made.problems.is_empty() { Ok(made.text) } else { Err(String::new()) }
    };
    let done = match args {
        ["--code", path] => code(path).map(|t| print!("{t}")),
        ["--check", path] => code(path).map(|_| println!("{path}: good")),
        ["--make", path, out] => load(path).and_then(|p| {
            let folder = path.replace('\\', "/");
            let folder = folder.rsplit_once('/').map_or(".", |f| f.0);
            let app = make::package(&p, folder)?;
            fs::write(out, &app).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}: {} {}, {} bytes", p.name, p.version, app.len());
            Ok(())
        }),
        ["--example", name, out] => match crate::examples::all().iter().find(|p| p.name == *name) {
            Some(p) => fs::write(out, file::write(p)).map_err(|e| format!("{out}: {e}")),
            None => Err(format!("there is no example {name}")),
        },
        ["--steps"] => {
            steps::What::ALL.iter().for_each(|w| println!("{:<10} {}", w.word(), w.says()));
            Ok(())
        }
        [o, ..] if o.starts_with("--") => {
            println!("{USAGE}");
            return Some(if *o == "--help" { 0 } else { 2 });
        }
        _ => return None,
    };
    Some(match done {
        Ok(()) => 0,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("appstudio: {e}");
            }
            1
        }
    })
}
