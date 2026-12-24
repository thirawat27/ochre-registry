//! Compiles SQLite, which lies in the source of Ochre (`userland/ports/sqlite`), with clang: the
//! same compiler that Ochre takes for programs in C. It needs no C library: what SQLite calls is in
//! `src/shims.rs`, and how it reaches files in `src/vfs.rs`.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const SETTINGS: &[&str] = &[
    "SQLITE_OS_OTHER=1",
    // One thread has the database.
    "SQLITE_THREADSAFE=0",
    "SQLITE_OMIT_LOAD_EXTENSION",
    "SQLITE_OMIT_DEPRECATED",
    // It would need memory that programs share.
    "SQLITE_OMIT_WAL",
    "SQLITE_MAX_MMAP_SIZE=0",
    "SQLITE_DEFAULT_MEMSTATUS=0",
    // A text in double quotes is a mistake and no text.
    "SQLITE_DQS=0",
    "SQLITE_TEMP_STORE=3",
    "SQLITE_ENABLE_FTS5",
    "SQLITE_ENABLE_RTREE",
    "SQLITE_ENABLE_STAT4",
    "SQLITE_WITHOUT_MSIZE",
    "HAVE_LOCALTIME_R=1",
];

/// Functions of a C library that SQLite calls. They get names of their own.
const SHIMS: &[&str] = &["malloc", "free", "realloc", "log", "localtime_r", "memchr", "strchr", "strcmp", "strcspn", "strlen", "strncmp", "strrchr", "strspn"];

fn fail(text: &str) -> ! {
    println!("cargo::error={text}");
    exit(1)
}

fn clang() -> PathBuf {
    let installed = env::var_os("ProgramFiles").map(|p| Path::new(&p).join("LLVM").join("bin").join("clang.exe"));
    let runs = |p: &PathBuf| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success());
    [Some("clang".into()), installed].into_iter().flatten().find(runs).unwrap_or_else(|| fail("clang is needed to compile SQLite"))
}

fn main() {
    let var = |name: &str| env::var(name).unwrap_or_default();
    let ochre = Path::new(&var("CARGO_MANIFEST_DIR")).join("../../../ochre-os");
    let source = ochre.join("userland/ports/sqlite/sqlite/sqlite3.c");
    if !source.exists() {
        fail(&format!("{} is missing: the source of Ochre has to be beside this repository", source.display()));
    }
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={}", source.display());
    let (arch, system) = (var("CARGO_CFG_TARGET_ARCH"), var("CARGO_CFG_TARGET_OS"));
    let is_ochre = system == "ochre";
    let target = if is_ochre { format!("{arch}-unknown-elf") } else { var("TARGET") };
    let object = Path::new(&var("OUT_DIR")).join("sqlite3.o");
    let mut c = Command::new(clang());
    c.arg(format!("--target={target}")).args(["-O2", "-std=gnu17", "-ffunction-sections", "-fdata-sections", "-fno-stack-protector", "-w"]);
    if is_ochre {
        c.args(["-fno-pic", "-fno-pie", "-fno-omit-frame-pointer"]);
    } else if system != "windows" {
        c.arg("-fPIC");
    }
    // The headers of Ochre on every computer, so that the tests see the code that Ochre runs.
    c.args(["-U_MSC_VER", "-nostdlibinc", "-isystem"]).arg(ochre.join("libs/system/libc/include"));
    c.args(SETTINGS.iter().map(|s| format!("-D{s}"))).args(SHIMS.iter().map(|s| format!("-D{s}=dbbrowser_{s}")));
    c.arg("-c").arg(&source).arg("-o").arg(&object);
    if !c.status().is_ok_and(|s| s.success()) {
        fail("clang could not compile SQLite");
    }
    println!("cargo::rustc-link-arg={}", object.display());
}
