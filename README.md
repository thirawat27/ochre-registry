# The registry of apps for Ochre

Apps that anybody can write and everybody can install, kept in Git. There is no server: this
repository is the registry of [Ochre-OS](https://github.com/thirawat27/Ochre-OS), and a bot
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

## Apps and games

By us, and installed with one click in the App Store.

### Office

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/calendar"><img src="apps/calendar/icon.png" width="64" height="64" alt=""></a><br><b>Calendar</b><br><sub>A month at a glance, with your events</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/contacts"><img src="apps/contacts/icon.png" width="64" height="64" alt=""></a><br><b>Contacts</b><br><sub>Names, numbers and addresses, from and to vCard files</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/mdview"><img src="apps/mdview/icon.png" width="64" height="64" alt=""></a><br><b>Markdown Reader</b><br><sub>Read Markdown notes and READMEs with headings, lists, quotes, code blocks and bold text laid out</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/ledger"><img src="apps/ledger/icon.png" width="64" height="64" alt=""></a><br><b>Money Book</b><br><sub>What comes in, what goes out, and where it went</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/notes"><img src="apps/notes/icon.png" width="64" height="64" alt=""></a><br><b>Sticky Notes</b><br><sub>Notes on coloured paper</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/todo"><img src="apps/todo/icon.png" width="64" height="64" alt=""></a><br><b>To-do</b><br><sub>Keep a list of things to do: add, tick off, remove and clear what is done; saved as you go</sub></td>
</tr>
</table>

### Pictures

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/studio3d"><img src="apps/studio3d/icon.png" width="64" height="64" alt=""></a><br><b>3D Studio</b><br><sub>Build scenes from solid shapes and turn them</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/colors"><img src="apps/colors/icon.png" width="64" height="64" alt=""></a><br><b>Colour Picker</b><br><sub>Pick colours by hue, saturation and lightness; copy them as hex, RGB or HSL and check text contrast</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/paint"><img src="apps/paint/icon.png" width="64" height="64" alt=""></a><br><b>Paint</b><br><sub>Draw with pencil, brush and shapes</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/imageview"><img src="apps/imageview/icon.png" width="64" height="64" alt=""></a><br><b>Photos</b><br><sub>Look at pictures, turn and enlarge them</sub></td>
</tr>
</table>

### Utilities

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/archives"><img src="apps/archives/icon.png" width="64" height="64" alt=""></a><br><b>Archives</b><br><sub>Look inside zip, tar and gz files, take files out and make new ones</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/calc"><img src="apps/calc/icon.png" width="64" height="64" alt=""></a><br><b>Calculator</b><br><sub>A calculator with a history, brackets and functions</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/charmap"><img src="apps/charmap/icon.png" width="64" height="64" alt=""></a><br><b>Characters</b><br><sub>Find a character and copy it</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/clock"><img src="apps/clock/icon.png" width="64" height="64" alt=""></a><br><b>Clock</b><br><sub>World clock, alarms, timer and stopwatch</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/compare"><img src="apps/compare/icon.png" width="64" height="64" alt=""></a><br><b>Compare Files</b><br><sub>What is different between two files or folders</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/usage"><img src="apps/usage/icon.png" width="64" height="64" alt=""></a><br><b>Disk Usage</b><br><sub>What takes the space on the disk</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/focus"><img src="apps/focus/icon.png" width="64" height="64" alt=""></a><br><b>Focus Timer</b><br><sub>Work in focused blocks with short and long breaks between them (the Pomodoro method)</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/magnifier"><img src="apps/magnifier/icon.png" width="64" height="64" alt=""></a><br><b>Magnifier</b><br><sub>A part of the screen, enlarged</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/network"><img src="apps/network/icon.png" width="64" height="64" alt=""></a><br><b>Network Tools</b><br><sub>Ping, names, ports and addresses</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/passgen"><img src="apps/passgen/icon.png" width="64" height="64" alt=""></a><br><b>Password Maker</b><br><sub>Strong random passwords and passphrases from the system&#x27;s random source, with their strength in bits</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/vault"><img src="apps/vault/icon.png" width="64" height="64" alt=""></a><br><b>Password Vault</b><br><sub>Passwords behind one password</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/qr"><img src="apps/qr/icon.png" width="64" height="64" alt=""></a><br><b>QR Maker</b><br><sub>Makes QR codes from text, links and Wi-Fi</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/logs"><img src="apps/logs/icon.png" width="64" height="64" alt=""></a><br><b>System Log</b><br><sub>What the system wrote down, with a filter</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/units"><img src="apps/units/icon.png" width="64" height="64" alt=""></a><br><b>Unit Converter</b><br><sub>Length, mass, temperature, volume, area, speed, data and time</sub></td>
</tr>
</table>

### For developers

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/hexview"><img src="apps/hexview/icon.png" width="64" height="64" alt=""></a><br><b>Hex Viewer</b><br><sub>Look inside any file byte by byte: offsets, hex and text side by side, go to an offset, find bytes</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/json"><img src="apps/json/icon.png" width="64" height="64" alt=""></a><br><b>JSON Viewer</b><br><sub>JSON as a tree, with search and errors in place</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/regex"><img src="apps/regex/icon.png" width="64" height="64" alt=""></a><br><b>Pattern Tester</b><br><sub>Try a pattern on a text while you type</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/showcase"><img src="apps/showcase/icon.png" width="64" height="64" alt=""></a><br><b>Showcase</b><br><sub>Every widget of Alovira, to look at and to try</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/convert"><img src="apps/convert/icon.png" width="64" height="64" alt=""></a><br><b>Text Converter</b><br><sub>Base64, URL, hashes, numbers and dates</sub></td>
</tr>
</table>

### Learning

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/mathquiz"><img src="apps/mathquiz/icon.png" width="64" height="64" alt=""></a><br><b>Maths Practice</b><br><sub>Quick sums for every age: addition, subtraction, times tables and division in rounds against the clock</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/typing"><img src="apps/typing/icon.png" width="64" height="64" alt=""></a><br><b>Typing Practice</b><br><sub>Practise touch typing in English or Thai and see your speed in words per minute and your accuracy</sub></td>
</tr>
</table>

### Games

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/merge"><img src="apps/merge/icon.png" width="64" height="64" alt=""></a><br><b>2048</b><br><sub>Slide the tiles and merge equal numbers until one reaches 2048; undo and best score</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/chess"><img src="apps/chess/icon.png" width="64" height="64" alt=""></a><br><b>Chess</b><br><sub>Thai chess (makruk) and international chess against the computer, with a friend, or computer against computer</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/blocks"><img src="apps/blocks/icon.png" width="64" height="64" alt=""></a><br><b>Falling Blocks</b><br><sub>Turn and place falling pieces to fill whole rows; levels speed up, with a ghost piece and hold</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/memory"><img src="apps/memory/icon.png" width="64" height="64" alt=""></a><br><b>Memory</b><br><sub>Turn over two cards at a time and find every pair in as few turns as you can</sub></td>
</tr>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/mines"><img src="apps/mines/icon.png" width="64" height="64" alt=""></a><br><b>Mines</b><br><sub>Find the mines without stepping on one</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/reversi"><img src="apps/reversi/icon.png" width="64" height="64" alt=""></a><br><b>Reversi</b><br><sub>Outflank and flip your opponent&#x27;s discs; play the computer at three levels or a friend</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/snake"><img src="apps/snake/icon.png" width="64" height="64" alt=""></a><br><b>Snake</b><br><sub>Eat, grow, and do not bite yourself</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/sudoku"><img src="apps/sudoku/icon.png" width="64" height="64" alt=""></a><br><b>Sudoku</b><br><sub>Number puzzles in three levels, each with exactly one solution; hints and mistake checks</sub></td>
</tr>
</table>

### Other

<table>
<tr>
<td align="center" valign="top" width="25%"><a href="apps/wavplay"><img src="apps/wavplay/icon.png" width="64" height="64" alt=""></a><br><b>Music</b><br><sub>Plays wav files, with lists</sub></td>
<td align="center" valign="top" width="25%"><a href="apps/piano"><img src="apps/piano/icon.png" width="64" height="64" alt=""></a><br><b>Piano</b><br><sub>Play with the keyboard or the mouse</sub></td>
</tr>
</table>

## Our own apps

`apps/` has the apps and games that do not come with the system, each in its own folder:

| | what it is |
|---|---|
| `Cargo.toml` | the name, and under `[package.metadata.ochre]` what the App Store shows |
| `src/` | the source; `src/th.txt` has the words in Thai |
| `icon.png`, `icon.svg` | the icon, and the drawing that it was made from |

`apps/chess-rules` is a library, and `apps/tests` has the boot cases: they start Ochre in QEMU,
install the apps and use them. The apps are under GPL-3.0-only (`apps/LICENSE`) and need the source
of Ochre beside this repository, in a folder called `ochre-os`. How to build, test and release them:
[CONTRIBUTING.md](CONTRIBUTING.md#our-own-apps).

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
