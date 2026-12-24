# The registry of apps for Ochre

Apps that anybody can write and everybody can install, kept in Git. There is no server: this
repository is the registry of [Ochre OS](https://github.com/thirawat27/Ochre-OS), and a bot
(`.github/workflows`) keeps it up to date.

| | written by | what it is |
|---|---|---|
| `sources/<name>.txt` | the author, in a pull request | the GitHub repository that the app comes from |
| `index/<name>.json` | the bot | every version: where its file is, its size and its SHA-256 |
| `index/<name>.png` | the bot | the icon of the newest version, for the App Store |
| `packages.txt` | the bot | the newest version of each app, which the App Store reads |
| `apps/` | us | the source of our own apps and games |

Each version of an app is one file, `<name>-<version>.oapp`, in the GitHub Releases of the
repository that it comes from. For the apps in `apps/` that is this one.

**Install one:** App Store in Ochre, or `pkg install <name>` in Terminal.
**Publish one:** [CONTRIBUTING.md](CONTRIBUTING.md).

## Our own apps

`apps/` has the apps and games that do not come with the system, each in its own folder:

| | what it is |
|---|---|
| `Cargo.toml` | the name, and under `[package.metadata.ochre]` what the App Store shows |
| `src/` | the source; `src/th.txt` has the words in Thai |
| `icon.png`, `icon.svg` | the icon, and the drawing that it was made from |

`apps/chess-rules` and `apps/ooxml` are libraries, and `apps/tests` has the boot cases: they start
Ochre in QEMU, install the apps and use them. The apps are under GPL-3.0-only (`apps/LICENSE`) and
need the source of Ochre beside this repository, in a folder called `ochre-os`. How to build, test
and release them: [CONTRIBUTING.md](CONTRIBUTING.md#our-own-apps).

## What the bot does

1. **A pull request with a new source**: takes the newest release and checks it (list below). If
   everything is right, starts the app in Ochre inside QEMU. A comment on the pull request says what
   came out, with a link to the log and the picture of the running app.
2. **After the merge, and every six hours**: looks for new releases of every app, checks their
   files in the same way (without starting them), and adds them to the index. An app that has a
   problem does not hold up the others.
3. **Files that change**: a version never changes after it is in the index. If somebody replaces
   the file of a release, the index keeps the old SHA-256, the run fails with a message, and the
   App Store refuses the file.

What is checked: the name is allowed and no program of Ochre has it; the repository has a licence
that GitHub knows; the release has the file; the file is what GitHub says it is (SHA-256); it can be
unpacked safely and is at most 64 MB; name and version in it are the same as in the release; its
programs are static programs for the processors that they are listed under; the icon, if there is
one, is a square PNG.

What is **not** checked: what an app does. An app runs with the rights of the person who starts it
and can read and change the files in `/home`. The registry says who published a file, and that you
get the same file as everybody else. It does not say that the app is good.

## Taking a version back

Set `"yanked": true` for it in `index/<name>.json`, in a pull request. This is the only change by
hand in `index/`, and `packages.txt` stays as it is: the bot writes it after the merge. The App Store
then offers the newest version that is left. Whoever has the app already keeps it.

To take an app out, remove `sources/<name>.txt`, `index/<name>.json` and `index/<name>.png`
together.

Is an app harmful? [Tell us](https://github.com/thirawat27/ochre-registry/issues/new/choose).

## On your own computer

The tool is in the source of Ochre. It needs [Rust](https://rustup.rs), Git and `curl`:

```sh
git clone https://github.com/thirawat27/Ochre-OS
git clone https://github.com/thirawat27/ochre-registry
cd Ochre-OS
cargo install --path tools/ochre --debug --locked   # the command `ochre`
ochre registry verify                  # is it sound? --deep: downloads every file too
ochre registry refresh                 # what the bot does after the merge. --only NAME: one app
ochre registry check ../ochre-registry/sources/NAME.txt   # one app, as in a pull request
```

The registry is somewhere else? `--dir FOLDER` tells where. GitHub answers 60 questions an hour, and
more if `GITHUB_TOKEN` has a token. `refresh` ends with 3 if some apps have a problem and the others
are done.
