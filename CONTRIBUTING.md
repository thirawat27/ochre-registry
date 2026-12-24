# Publish an app

You need an app for Ochre in a public repository on GitHub, with a licence. No app yet?
[Writing an app](https://github.com/thirawat27/Ochre-OS/blob/main/docs/APPS.md) begins with nothing.
Rust and C work, and everything else that makes a static program for Ochre.

## Three steps

1. **Make the file.** In the folder with the source of Ochre, after
   `cargo install --path tools/ochre --debug --locked`:

   ```sh
   ochre app ../stars        # build/apps/stars-0.1.0.oapp, for both processors
   ```

   Name and version come from your `Cargo.toml` (or from the file `PACKAGE`).
2. **Make a release** in your repository. Its tag is the version, `v0.1.0` or `0.1.0`, and
   `stars-0.1.0.oapp` is one of its files. Drafts and pre-releases are not looked at.

   A project from `ochre new-app ../stars` has a workflow that does steps 1 and 2 for every tag:
   `git tag v0.1.0`, then `git push origin v0.1.0`.
3. **Open a pull request here** that adds one file. It is called like the app, `sources/stars.txt`,
   and has one line, your repository:

   ```text
   your-name/your-repository
   ```

   No Git at hand? [Make the file in the browser](https://github.com/thirawat27/ochre-registry/new/main/sources):
   GitHub makes the pull request for you.

The bot answers with a comment. When everything is right and somebody has merged it, the bot adds the
app, and the App Store shows it. After that you only make releases: the bot looks for them every six
hours.

To see before what the bot will say, put both repositories beside each other and run this in the
folder of Ochre:

```sh
ochre registry check ../ochre-registry/sources/stars.txt
```

## Rules

- **Names** have up to 32 lower-case letters, digits and `-`, and start with a letter. No `-` at the
  end and no `--`. The first one to come gets a name. Names of the programs of Ochre are taken.
- **Versions** are one to four numbers with dots, like `1.2.0`, without words like `beta`. A version
  is for good: never replace its file. To repair one, publish the next.
- **The file** has at most 64 MB. The icon is a square PNG picture of 32 to 512 pixels.
- **Moved to another repository?** Change the line in your source. The versions that are here stay.
- **A version or the whole app has to go?** See
  [Taking a version back](README.md#taking-a-version-back).

## Our own apps

This is about the apps in `apps/`. They use the libraries in the source of Ochre, so both
repositories have to be beside each other, under these names:

```sh
git clone https://github.com/thirawat27/Ochre-OS ochre-os
git clone https://github.com/thirawat27/ochre-registry
cd ochre-os
```

Everything runs in the folder of Ochre, which also says which version of Rust is taken:

```sh
cargo test --workspace --manifest-path ../ochre-registry/apps/Cargo.toml
cargo run -p ochre -- preview ../ochre-registry/apps/chess   # what it looks like, without Ochre
cargo run -p ochre -- app ../ochre-registry/apps/chess       # build/apps/chess-1.0.0.oapp
cargo run -p ochre -- suite --cases ../ochre-registry/apps/tests --skip host-unit-tests
```

The last one starts Ochre in QEMU, once for each case. `--only units-sudoku` runs one case, and
`--arch x86_64` one processor. The line `apps:` of a case names the apps it needs: build those before.

**Add an app:** make a folder in `apps/` with the same files as the others. `Cargo.toml` takes the
version, the edition and the licence from the workspace. `apps/passgen` is a small one to look at. Write
unit tests, and add the app to a case in `apps/tests` or write a new one. Its `sources/<name>.txt`
comes after the first release that has the app: before, the check finds no file.

**Release:** all apps have one version and come out together.

1. Change `version` in `apps/Cargo.toml`, run the tests (that also changes `apps/Cargo.lock`), and
   merge both.
2. `git tag v1.1.0`, then `git push origin v1.1.0`. The tag has to be the version with a `v`.

`.github/workflows/apps.yml` then runs the tests, builds every app for both processors, runs the boot
cases, and only then makes the release with all files. The bot finds it within six hours; *Run
workflow* at the workflow *Refresh* makes it look at once.

## If the bot finds a problem

Mend it and push again: the bot checks every push. If only your release was wrong, close the pull
request and open it again: that starts the check too.

| it says | what to do |
|---|---|
| it does not name a repository as owner/repo | write only `your-name/your-repository` into the file |
| there is no public repository … | look for a typing mistake; private repositories do not work |
| no licence that GitHub knows | add a `LICENSE` file with the text of a common licence |
| no release … has the file | the tag has to be the version, and the file `NAME-VERSION.oapp` |
| the app in the file is called … | the source file has to be called like the app |
| has the version … and the release … | build the file again from the tag |
| is not a program for … | link statically (`ochre app` and `ochre cc` do) |
| has to be a square PNG picture … | replace `icon.png`, then make a new version |
| is not a valid package name | see *Names* above; the file must not have a blank in its name |
| is the name of a program of Ochre | take another name, in the app too |
| a file there is called NAME.txt | the source has another ending, or a blank before it |
| the bot writes this file … | take `index/` and `packages.txt` out of your pull request |
| does not run in Ochre | open the log and the picture behind the link in the comment |
| ended without a report, or did not work | it may be our mistake: [tell us](https://github.com/thirawat27/ochre-registry/issues/new/choose) |
