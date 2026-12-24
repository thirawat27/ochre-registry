//! App Packer: makes an app file (`.oapp`) from a folder with a program or a script, checks it as
//! the registry does, tries it, looks into others, and writes what is needed to publish one. It
//! sends nothing.
//!
//! From a terminal: `packer --make FOLDER [OUT.oapp]`, `packer --check FILE.oapp`,
//! `packer --list FILE.oapp`.

mod project;
pub mod rules;
mod runner;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use alovira::prelude::*;
use alovira::{FileDialog, icons, kit, waker};
use archive::app::{App as AppParts, FILES, ICON, MANIFEST, PROGRAMS};
use pkg::Manifest;

use project::{Form, Project};

const NEW_SOURCE: &str = "https://github.com/thirawat27/ochre-registry/new/main/sources";
/// Apps that are only tried go here.
const TRIES: &str = "/home/.packer-tries";

fn log(s: &str) {
    rt::log(&format!("packer: {s}"));
}

fn size_text(bytes: u64) -> String {
    if bytes < 1 << 20 { format!("{} KB", bytes.div_ceil(1024)) } else { format!("{:.1} MB", bytes as f64 / (1 << 20) as f64) }
}

/// An app file that was looked at.
struct Inside {
    path: String,
    bytes: Arc<Vec<u8>>,
    size: u64,
    parts: Vec<(String, u64)>,
    manifest: Option<Manifest>,
    icon: Option<Vec<u8>>,
    /// Why the registry would not take it.
    fault: Option<String>,
}

impl Inside {
    fn open(path: &str) -> Result<Self, String> {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if size > 4 * rules::MAX_FILE {
            return Err("it is too large to be an app".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let app = AppParts::open(&bytes[..]).map_err(|e| e.to_string())?;
        let small = |name: &str| app.read(&bytes[..], app.part(name)?, 1 << 20).ok();
        let manifest = small(MANIFEST).and_then(|t| pkg::parse_app(&String::from_utf8(t).ok()?).ok());
        let icon = small(ICON);
        let parts = app.parts.iter().map(|p| (p.name.clone(), p.size)).collect();
        Ok(Self { path: path.into(), size, parts, manifest, icon, fault: rules::check(&bytes).err(), bytes: Arc::new(bytes) })
    }

    fn part(&self, name: &str) -> Result<Vec<u8>, String> {
        let app = AppParts::open(&self.bytes[..]).map_err(|e| e.to_string())?;
        let part = app.part(name).ok_or("it is not in the file")?;
        app.read(&self.bytes[..], part, archive::app::MAX_PROGRAM).map_err(|e| e.to_string())
    }
}

/// An app file that was made.
#[derive(Clone)]
struct Made {
    path: String,
    manifest: Manifest,
    size: u64,
    /// Processors that it has a program for.
    processors: Vec<String>,
}

enum Done {
    Read(Result<Project, String>),
    Made(Result<Made, String>),
    Inside(Result<Inside, String>),
    Tried(Result<(), String>),
}

struct Packer {
    page: usize,
    /// What is being done in another thread.
    work: Option<Receiver<Done>>,
    project: Option<Project>,
    form: Form,
    /// Which script is started, and whether the rest of the folder comes along.
    script: usize,
    all: bool,
    /// The user has asked for the file, so faults are shown.
    asked: bool,
    taken: (String, bool),
    icon: Option<ImageId>,
    icon_fault: Option<String>,
    made: Option<Made>,
    error: Option<String>,
    repository: String,
    inside: Option<Inside>,
    inside_icon: Option<ImageId>,
    chosen: Option<GridCell>,
}

impl Packer {
    fn new(file: Option<String>) -> Self {
        let mut p = Self {
            page: 0,
            work: None,
            project: None,
            form: Form::default(),
            script: 0,
            all: true,
            asked: false,
            taken: (String::new(), false),
            icon: None,
            icon_fault: None,
            made: None,
            error: None,
            repository: String::new(),
            inside: None,
            inside_icon: None,
            chosen: None,
        };
        if let Some(f) = file {
            p.open(f);
        }
        p
    }

    fn pages() -> [(Icon, &'static str); 3] {
        [(icons::PACKAGE, tr("Make")), (icons::UPLOAD, tr("Publish")), (icons::SEARCH, tr("Look inside"))]
    }

    fn begin(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let (send, get) = channel();
        self.error = None;
        let run = move || {
            _ = send.send(job());
            waker().wake();
        };
        match std::thread::Builder::new().name("work".into()).stack_size(1 << 20).spawn(run) {
            Ok(_) => self.work = Some(get),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// A folder to make an app from, or an app file to look into.
    fn open(&mut self, path: String) {
        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
            self.page = 0;
            self.begin(move || Done::Read(Project::read(Path::new(&path))));
        } else {
            self.page = 2;
            self.begin(move || Done::Inside(Inside::open(&path)));
        }
    }

    fn hear(&mut self, ui: &mut Ui) {
        let Some(done) = self.work.as_ref().and_then(|w| w.try_recv().ok()) else { return };
        self.work = None;
        match done {
            Done::Read(Ok(p)) => {
                let folder = p.folder.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let same = self.project.as_ref().is_some_and(|old| old.folder == p.folder);
                if !same {
                    self.form = match &p.manifest {
                        Some(Ok(m)) => Form::from(m),
                        _ => Form::for_folder(&folder),
                    };
                    (self.asked, self.script, self.made) = (false, 0, None);
                }
                self.show_icon(ui, p.icon.clone());
                log(&format!("read {} with {} programs and {} scripts", folder, p.programs.len(), p.scripts.len()));
                self.project = Some(p);
            }
            Done::Read(Err(e)) => self.error = Some(format!("{} {e}", tr("The folder cannot be read:"))),
            Done::Made(Ok(m)) => {
                log(&format!("made {} ({})", m.path, size_text(m.size)));
                ui.toast(tr("The app file is made"));
                self.made = Some(m);
            }
            Done::Made(Err(e)) => {
                log(&format!("not made: {e}"));
                self.error = Some(format!("{} {e}", tr("The app file was not made:")));
            }
            Done::Inside(Ok(i)) => {
                if let Some(old) = self.inside_icon.take() {
                    ui.ctx.remove_image(old);
                }
                self.inside_icon = i.icon.as_deref().and_then(|b| picture(ui, b));
                self.chosen = None;
                self.inside = Some(i);
            }
            Done::Inside(Err(e)) => self.error = Some(format!("{} {e}", tr("This is no app file:"))),
            Done::Tried(Ok(())) => ui.toast(tr("The app starts")),
            Done::Tried(Err(e)) => self.error = Some(format!("{} {e}", tr("The app cannot be started:"))),
        }
    }

    fn show_icon(&mut self, ui: &mut Ui, path: Option<PathBuf>) {
        if let Some(old) = self.icon.take() {
            ui.ctx.remove_image(old);
        }
        self.icon_fault = None;
        let Some(path) = path else { return };
        match std::fs::read(&path) {
            Ok(b) => {
                self.icon_fault = rules::check_icon(&b).err();
                self.icon = if self.icon_fault.is_none() { picture(ui, &b) } else { None };
                if self.icon.is_none() {
                    self.icon_fault.get_or_insert_with(|| tr("The picture is damaged").into());
                }
            }
            Err(e) => self.icon_fault = Some(e.to_string()),
        }
        if let Some(p) = &mut self.project {
            p.icon = Some(path);
        }
    }

    fn make(&mut self) {
        self.asked = true;
        self.look_at_name();
        if self.form.faults(self.taken.1).any() || self.icon_fault.is_some() {
            self.error = Some(tr("Mend the fields that are marked, and make the file again").into());
            return;
        }
        let Some(project) = self.project.clone() else { return };
        let (form, script, all) = (self.form.clone(), self.script, self.all);
        self.begin(move || Done::Made(make(&project, &form, script, all, None)));
    }

    /// Asks the disk only when the name is another one.
    fn look_at_name(&mut self) {
        let name = self.form.name.trim();
        if self.taken.0 != name {
            self.taken = (name.into(), rules::is_taken(name));
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        let one = |ui: &mut Ui, name: &str| ui.ctx.chosen_files(name).and_then(|f| f.into_iter().next()).map(|p| p.to_string_lossy().into_owned());
        let dropped = ui.ctx.input.files.first().map(|p| p.to_string_lossy().into_owned());
        if let Some(p) = one(ui, "folder").or_else(|| one(ui, "app")).or(dropped) {
            self.open(p);
        }
        if let Some(p) = one(ui, "icon") {
            self.show_icon(ui, Some(p.into()));
        }
        if let Some(p) = one(ui, "part")
            && let Some(name) = self.chosen.and_then(|c| Some(self.inside.as_ref()?.parts.get(c.row)?.0.clone()))
            && let Some(inside) = &self.inside
        {
            match inside.part(&name).and_then(|d| std::fs::write(&p, d).map_err(|e| e.to_string())) {
                Ok(()) => ui.toast(tr("Saved")),
                Err(e) => self.error = Some(format!("{} {e}", tr("The copy was not saved:"))),
            }
        }
        if let (Some(p), Some(line)) = (one(ui, "source"), rules::repository(&self.repository)) {
            match std::fs::write(&p, line + "\n") {
                Ok(()) => ui.toast(tr("Saved")),
                Err(e) => self.error = Some(format!("{} {e}", tr("The copy was not saved:"))),
            }
        }
    }

    fn choose_folder(ctx: &mut Context) {
        ctx.choose_files(FileDialog::folder("folder").title(tr("Folder of the app")).starts_in("/home"));
    }

    fn choose_app(ctx: &mut Context) {
        ctx.choose_files(FileDialog::open("app").title(tr("Open an app file")).kind(tr("Apps"), &["oapp"]).starts_in("/home"));
    }

    fn make_page(&mut self, ui: &mut Ui) {
        let Some(project) = &self.project else {
            let text = tr("It holds your program for each processor, or a script (.bas or .wasm), and maybe icon.png and a folder files.");
            if self.work.is_none() && kit::empty(ui, icons::PACKAGE, tr("Choose the folder of your app"), text, Some(tr("Choose folder…"))) {
                Self::choose_folder(ui.ctx);
            }
            return;
        };
        let name = project.folder.file_name().map_or("/".into(), |n| n.to_string_lossy().into_owned());
        self.look_at_name();
        let (mut make, mut again) = (false, false);
        kit::page(ui, "make", &name, |ui| {
            ui.spacing = 12.0;
            self.program(ui);
            self.fields(ui);
            again = ui.add(Button::new(tr("Read the folder again")).icon(icons::REFRESH).plain()).clicked;
            ui.separator();
            if let Some(m) = &self.made {
                Banner::success(m.path.as_str()).text(format!("{}, {}", size_text(m.size), m.processors.join(" + "))).show(ui);
            }
            ui.row_right(|ui| {
                if let Some(m) = self.made.clone()
                    && ui.add(Button::new(tr("Try it")).icon(icons::PLAY)).clicked
                {
                    self.begin(move || Done::Tried(try_app(&m.path)));
                }
                let ready = self.work.is_none() && self.project.as_ref().is_some_and(|p| !p.programs.is_empty() || !p.scripts.is_empty());
                make = ui.enabled(ready, |ui| ui.add(Button::new(tr("Make the app file")).prominent()).clicked);
            });
        });
        if make {
            self.make();
        }
        if again && let Some(p) = &self.project {
            let folder = p.folder.clone();
            self.begin(move || Done::Read(Project::read(&folder)));
        }
    }

    /// What was found in the folder.
    fn program(&mut self, ui: &mut Ui) {
        let Some(p) = &self.project else { return };
        if let Some(Err(e)) = &p.manifest {
            Banner::warning(tr("The file PACKAGE cannot be used")).text(e.as_str()).show(ui);
        }
        if p.too_many {
            Banner::warning(tr("The folder has too many files, so some are left out")).show(ui);
        }
        if p.is_script() {
            let names: Vec<&str> = p.scripts.iter().map(|s| s.name.as_str()).collect();
            ui.caption(tr("Starts with"));
            let width = ui.available_width();
            ComboBox::new("script", &mut self.script, &names).width(width).show(ui);
            let rest = p.others.len() + p.scripts.len() - 1;
            if rest > 0 {
                ui.checkbox(format!("{} ({rest})", tr("Take the other files of the folder along")), &mut self.all);
            }
            ui.caption(tr("The app starts the script in a Terminal. It also holds the program of App Packer that does this, some MB."));
        } else if p.programs.is_empty() {
            Banner::error(tr("There is no program in this folder"))
                .text(tr("Put a program for Ochre into it, or a script that ends with .bas or .wasm."))
                .show(ui);
        } else {
            ui.caption(tr("Programs"));
            for (arch, item) in &p.programs {
                ui.row(|ui| {
                    ui.add(Badge::new(arch.as_str()));
                    ui.label(item.name.as_str());
                    ui.secondary(size_text(item.size));
                });
            }
            if let Some(missing) = pkg::ARCHES.iter().find(|a| !p.programs.iter().any(|(b, _)| b == *a)) {
                Banner::info(format!("{} {missing}", tr("There is no program for"))).text(tr("Computers with such a processor cannot run the app.")).show(ui);
            }
        }
        if !p.files.is_empty() {
            ui.secondary(format!("{} {}, {}", p.files.len(), tr("files for the program"), size_text(p.files.iter().map(|f| f.size).sum())));
        }
    }

    fn fields(&mut self, ui: &mut Ui) {
        let faults = if self.asked {
            self.form.faults(self.taken.1)
        } else {
            project::Faults { name: self.taken.1.then_some("A program of the system has this name"), ..Default::default() }
        };
        let mut choose = false;
        ui.row(|ui| {
            ui.spacing = 16.0;
            let r = ui.allocate(vec2(72.0, 72.0));
            let (fill, ink) = (ui.surface.fill(), ui.surface.tertiary());
            match &self.icon {
                Some(i) => ui.painter().image(r, 0.0, *i),
                None => {
                    ui.painter().fill(r, Corners::Round(16.0), fill);
                    ui.painter().icon(r.center(), 28.0, icons::PHOTO, ink);
                }
            }
            ui.column(ui.available_width(), |ui| {
                ui.spacing = 6.0;
                ui.strong(tr("Icon"));
                match &self.icon_fault {
                    Some(e) => {
                        let (style, ink) = (ui.ctx.theme.caption(), ui.ctx.theme.danger);
                        ui.text(e, &style, ink);
                    }
                    None => _ = ui.caption(tr("A square PNG picture of 32 to 512 pixels, best 128")),
                }
                choose = ui.add(Button::new(tr("Choose…")).small()).clicked;
            });
        });
        if choose {
            ui.ctx.choose_files(FileDialog::open("icon").title(tr("Icon")).kind("PNG", &["png"]).starts_in("/home"));
        }
        let f = &mut self.form;
        let field = |ui: &mut Ui, name: &str, hint: &str, text: &mut String, fault: Option<&'static str>| {
            ui.spacing = 4.0;
            ui.caption(name.to_owned());
            let width = ui.available_width();
            let mut t = TextField::new(hint, text).width(width).max_length(pkg::MAX_FIELD).name(name);
            if let Some(e) = fault {
                t = t.error(tr(e));
            }
            ui.add(t);
        };
        let half = [Length::Fill(1.0), Length::Fill(1.0)];
        ui.columns(&half, |ui, i| match i {
            0 => field(ui, tr("Name"), "my-app", &mut f.name, faults.name),
            _ => field(ui, tr("Version"), "0.1.0", &mut f.version, faults.version),
        });
        ui.columns(&half, |ui, i| match i {
            0 => field(ui, tr("Title in English"), "My App", &mut f.title, faults.title),
            _ => field(ui, tr("Title in Thai"), "แอปของฉัน", &mut f.title_th, None),
        });
        field(ui, tr("What it does, in English"), "", &mut f.summary, faults.summary);
        field(ui, tr("What it does, in Thai"), "", &mut f.summary_th, None);
        ui.spacing = 12.0;
        ui.columns(&half, |ui, i| match i {
            0 => {
                ui.spacing = 4.0;
                ui.caption(tr("Category"));
                let names: Vec<&str> = pkg::CATEGORIES.iter().map(|c| category(c)).collect();
                let width = ui.available_width();
                ComboBox::new("category", &mut f.category, &names).width(width).show(ui);
            }
            _ => field(ui, tr("Opens files that end with"), "txt csv", &mut f.opens, faults.opens),
        });
    }

    fn publish_page(&mut self, ui: &mut Ui) {
        let name = Some(self.form.name.trim()).filter(|n| pkg::check_name(n).is_ok()).unwrap_or("my-app").to_owned();
        let version = pkg::Version::parse(self.form.version.trim()).map_or("0.1.0".into(), |v| v.to_string());
        let mut save = false;
        kit::page(ui, "publish", tr("Publish"), |ui| {
            ui.spacing = 12.0;
            ui.label(tr("The App Store shows apps from public repositories on GitHub. App Packer sends nothing: you do these steps yourself."));
            step(ui, 1, tr("Put the source into a public repository with a licence"));
            ui.caption(tr("Repository"));
            let good = rules::repository(&self.repository);
            let wrong = good.is_none() && !self.repository.trim().is_empty();
            let width = ui.available_width();
            let mut t = TextField::new(tr("owner/repository, or its address"), &mut self.repository).width(width).max_length(250).name(tr("Repository"));
            if wrong {
                t = t.error(tr("This does not name a repository on GitHub"));
            }
            ui.add(t);
            step(ui, 2, tr("Make a release there"));
            copied(ui, tr("Its tag"), &format!("v{version}"));
            copied(ui, tr("The file in it"), &format!("{name}-{version}.oapp"));
            ui.caption(tr("It must not be a draft or a pre-release. Never replace the file of a version: publish the next one."));
            step(ui, 3, tr("Open a pull request that adds one file"));
            copied(ui, tr("The page that makes it"), NEW_SOURCE);
            copied(ui, tr("Name of the file"), &format!("sources/{name}.txt"));
            copied(ui, tr("What is in it"), good.as_deref().unwrap_or(tr("Fill in the repository above")));
            ui.row_right(|ui| {
                save = ui.enabled(good.is_some(), |ui| ui.add(Button::new(tr("Save the file…")).icon(icons::DOWNLOAD)).clicked);
            });
            ui.caption(tr(
                "The bot there answers with a comment. When somebody has merged it, the App Store shows the app, and later releases come by themselves.",
            ));
        });
        if save {
            ui.ctx
                .choose_files(FileDialog::save("source").title(tr("Save the file")).kind("TXT", &["txt"]).starts_in("/home").file_name(format!("{name}.txt")));
        }
    }

    fn inside_page(&mut self, ui: &mut Ui) {
        let Some(i) = &self.inside else {
            if self.work.is_none()
                && kit::empty(
                    ui,
                    icons::SEARCH,
                    tr("Look into an app"),
                    tr("See what an app file says about itself and what is in it."),
                    Some(tr("Open app file…")),
                )
            {
                Self::choose_app(ui.ctx);
            }
            return;
        };
        let mut save = None;
        ui.padded(Insets { left: 16.0, top: 12.0, right: 16.0, bottom: 8.0 }, |ui| {
            ui.spacing = 10.0;
            ui.row(|ui| {
                ui.spacing = 14.0;
                if let Some(icon) = &self.inside_icon {
                    let r = ui.allocate(vec2(56.0, 56.0));
                    ui.painter().image(r, 0.0, *icon);
                }
                ui.column(ui.available_width(), |ui| {
                    ui.spacing = 4.0;
                    let file = i.path.rsplit(['/', '\\']).next().unwrap_or(&i.path).to_owned();
                    match &i.manifest {
                        Some(m) => {
                            let lang = if alovira::is_thai() { "th" } else { "en" };
                            ui.heading(format!("{} {}", m.title_in(lang), m.version));
                            ui.secondary(m.summary_in(lang).to_owned());
                            let opens = if m.opens.is_empty() { String::new() } else { format!("  ·  .{}", m.opens.join(" .")) };
                            ui.caption(format!("{file}  ·  {}  ·  {}{opens}", size_text(i.size), category(&m.category)));
                        }
                        None => _ = ui.heading(file),
                    }
                });
            });
            match &i.fault {
                None => Banner::success(tr("It keeps to the rules of the registry")).show(ui),
                Some(e) => Banner::error(tr("The registry would not take it")).text(e.as_str()).show(ui),
            };
        });
        let columns = [Column::new(tr("What")).width(150.0), Column::new(tr("Name")).fill(), Column::new(tr("Size")).width(90.0).at_end()];
        DataGrid::new("parts", &columns).selected(&mut self.chosen).row_height(30.0).height(ui.available_height()).show(ui, i.parts.len(), |c| {
            let (name, size) = &i.parts[c.row];
            match c.column {
                0 => what(name).into(),
                1 => name.as_str().into(),
                _ => size_text(*size).into(),
            }
        });
        kit::shelf(ui, self.chosen.is_some(), |ui| {
            if ui.add(Button::new(tr("Save a copy…")).icon(icons::DOWNLOAD).plain()).clicked {
                save = self.chosen.and_then(|c| i.parts.get(c.row)).map(|p| p.0.rsplit('/').next().unwrap_or(&p.0).to_owned());
            }
        });
        if let Some(name) = save {
            ui.ctx.choose_files(FileDialog::save("part").title(tr("Save a copy")).starts_in("/home").file_name(name));
        }
    }
}

fn picture(ui: &mut Ui, png: &[u8]) -> Option<ImageId> {
    let p = alovira::decode(png)?;
    ui.ctx.add_image(p.width, p.height, p.rgba)
}

fn category(name: &str) -> &'static str {
    tr(match name {
        "games" => "Games",
        "utilities" => "Utilities",
        "education" => "Education",
        "graphics" => "Graphics",
        "office" => "Office",
        "development" => "Development",
        _ => "Other",
    })
}

fn what(part: &str) -> &'static str {
    tr(match part {
        MANIFEST => "Description",
        ICON => "Icon",
        p if p.starts_with(PROGRAMS) => "Program",
        p if p.starts_with(FILES) => "File of the program",
        _ => "Does not belong there",
    })
}

fn step(ui: &mut Ui, n: usize, text: &str) {
    ui.space(8.0);
    ui.subheading(format!("{n}. {text}"));
}

/// A text with a button that copies it.
fn copied(ui: &mut Ui, name: &str, text: &str) {
    ui.row(|ui| {
        ui.column(130.0_f32.min(ui.available_width() / 3.0), |ui| ui.secondary(name.to_owned()));
        let style = TextStyle::new(13.0).monospace().max_lines(1);
        let l = ui.layout_text(text, &style, Some(ui.available_width() - 44.0));
        let (r, ink) = (ui.allocate(l.size), ui.surface.text());
        ui.painter().text(r.min, &l, ink);
        ui.row_right(|ui| {
            if ui.add(Button::icon_only(icons::COPY).plain().small().id((name, "copy"))).tooltip(ui, tr("Copy")).clicked {
                ui.ctx.copy_text(text.to_owned());
                ui.toast(tr("Copied"));
            }
        });
    });
}

/// Makes the file next to the things that it is made from, or at `out`, and keeps the form there
/// as `PACKAGE` for the next time.
fn make(p: &Project, form: &Form, script: usize, all: bool, out: Option<&str>) -> Result<Made, String> {
    let manifest = form.manifest()?;
    let contents = p.contents(manifest.clone(), script, all)?;
    let processors = contents.programs.iter().map(|p| p.0.clone()).collect();
    let file = rules::write(&contents)?;
    let path = out.map_or_else(|| p.folder.join(rules::file_name(&manifest)), PathBuf::from);
    put(&path, &file)?;
    if !matches!(&p.manifest, Some(Ok(m)) if *m == manifest) {
        put(&p.folder.join(MANIFEST), manifest.to_text().as_bytes())?;
    }
    Ok(Made { path: path.to_string_lossy().into_owned(), manifest, size: file.len() as u64, processors })
}

/// Writes a file whole, or not at all.
fn put(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, path)).map_err(|e| {
        _ = std::fs::remove_file(&new);
        format!("{}: {e}", path.display())
    })
}

/// Starts a copy, so that the file can be made again while the app runs.
fn try_app(path: &str) -> Result<(), String> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("app.oapp");
    // Those of last time. One that still runs may keep its file.
    _ = std::fs::remove_dir_all(TRIES);
    std::fs::create_dir_all(TRIES).map_err(|e| e.to_string())?;
    let copy = format!("{TRIES}/{name}");
    std::fs::copy(path, &copy).map_err(|e| e.to_string())?;
    let pid = rt::proc::spawn(&copy, &[]).map_err(|e| rt::abi::err::name(e).to_owned())?;
    // A program that cannot run ends at once.
    match rt::proc::wait_timeout(pid, 1500) {
        Ok(0) | Err(_) => Ok(()),
        Ok(code) => Err(format!("it ended at once with {code}")),
    }
}

impl Program for Packer {
    fn header(&mut self, ui: &mut Ui) {
        kit::sections_menu(ui, &mut self.page, &Self::pages());
        ui.row_right(|ui| {
            if self.work.is_some() {
                ui.add(Spinner::default().diameter(18.0));
            }
            let (there, text) = match self.page {
                0 => (self.project.is_some(), tr("Choose folder…")),
                2 => (self.inside.is_some(), tr("Open app file…")),
                _ => (false, ""),
            };
            if there && ui.add(Button::icon_only(icons::FOLDER).small().id("open")).tooltip(ui, text).clicked {
                if self.page == 0 { Self::choose_folder(ui.ctx) } else { Self::choose_app(ui.ctx) }
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.hear(ui);
        self.files(ui);
        if ui.ctx.input.take_shortcut('o') {
            if self.page == 2 { Self::choose_app(ui.ctx) } else { Self::choose_folder(ui.ctx) }
        }
        let mut page = self.page;
        kit::sections(ui, &mut page, &Self::pages(), |ui, _| {
            ui.spacing = 0.0;
            let mut shown = true;
            if let Some(e) = &self.error {
                ui.padded(12.0, |ui| Banner::error(e.as_str()).dismissible(&mut shown).show(ui));
            }
            if !shown {
                self.error = None;
            }
            match self.page {
                0 => self.make_page(ui),
                1 => self.publish_page(ui),
                _ => self.inside_page(ui),
            }
        });
        self.page = page;
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match args[..] {
        ["--make", folder, ref out @ ..] if out.len() < 2 => Project::read(Path::new(folder)).and_then(|p| {
            let form = match &p.manifest {
                Some(Ok(m)) => Form::from(m),
                Some(Err(e)) => return Err(format!("{MANIFEST}: {e}")),
                None => return Err(format!("the folder needs the file {MANIFEST} with name, version, title, summary and category")),
            };
            if rules::is_taken(&form.name) {
                return Err(format!("{} is the name of a program of the system", form.name));
            }
            make(&p, &form, 0, true, out.first().copied())
                .map(|m| format!("made {} {} for {}", m.manifest.name, m.manifest.version, m.processors.join(" and ")))
        }),
        ["--check", file] => std::fs::read(file).map_err(|e| e.to_string()).and_then(|b| rules::check(&b)).map(|m| format!("{} {} is good", m.name, m.version)),
        ["--list", file] => Inside::open(file).map(|i| {
            i.parts.iter().for_each(|(n, s)| println!("{s:>10}  {n}"));
            format!("{} parts", i.parts.len())
        }),
        _ => return None,
    })
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("packer: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("packer: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: packer [FOLDER | FILE.oapp | --make FOLDER [OUT.oapp] | --check FILE.oapp | --list FILE.oapp]");
            2
        }
    }
}

pub fn main() {
    // This program is also in the apps that it makes from scripts.
    if let Some(code) = runner::run() {
        std::process::exit(code);
    }
    alovira::add_words(include_str!("th.txt"));
    let mut args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    log("ready");
    let file = args.drain(..).next().map(|a| std::path::absolute(&a).map_or(a, |p| p.to_string_lossy().into_owned()));
    App::new(tr("App Packer")).size(860.0, 640.0).run_program(Packer::new(file));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_make_check_and_list() {
        let folder = std::env::temp_dir().join(format!("packer-command-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let of = |n: &str| folder.join(n).to_string_lossy().into_owned();
        let run = |a: &[&str]| answer(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let whole = folder.to_string_lossy().into_owned();
        assert!(run(&["--make", &whole]).unwrap().unwrap_err().contains("PACKAGE"));
        std::fs::write(of("PACKAGE"), "name: hi\nversion: 1.2\ntitle: Hi\nsummary: Says hi\ncategory: games\n").unwrap();
        assert!(run(&["--make", &whole]).unwrap().unwrap_err().contains("no program"));
        std::fs::write(of("hi"), rules::tests::elf("x86_64")).unwrap();
        assert_eq!(run(&["--make", &whole]), Some(Ok("made hi 1.2 for x86_64".into())));
        assert_eq!(run(&["--check", &of("hi-1.2.oapp")]), Some(Ok("hi 1.2 is good".into())));
        assert_eq!(run(&["--list", &of("hi-1.2.oapp")]), Some(Ok("2 parts".into())));
        assert!(run(&["--check", &of("hi")]).unwrap().is_err() && run(&["--list", &of("none")]).unwrap().is_err());
        assert_eq!([run(&[]), run(&["--make"]), run(&["--check", "a", "b"]), run(&["--what"])], [None, None, None, None]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_app_is_shown_with_its_fault() {
        let path = std::env::temp_dir().join(format!("packer-inside-{}.oapp", std::process::id()));
        let mut c = rules::tests::sample();
        c.files.push(("x".into(), b"y".to_vec()));
        std::fs::write(&path, rules::write(&c).unwrap()).unwrap();
        let i = Inside::open(path.to_str().unwrap()).unwrap();
        assert!(i.fault.is_none() && i.manifest.is_some());
        assert_eq!((i.part("files/x"), i.part("files/z").is_err()), (Ok(b"y".to_vec()), true));
        std::fs::write(&path, b"nonsense").unwrap();
        assert!(Inside::open(path.to_str().unwrap()).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
