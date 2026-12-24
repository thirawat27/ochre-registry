//! What an app that is being made consists of: its pages, the parts on them, its values, and the
//! steps that run when something happens.

/// The window of an app, at least and at most.
pub const SMALLEST: (i32, i32) = (200, 140);
pub const LARGEST: (i32, i32) = (1200, 800);
/// Places on a page go by this.
pub const GRID: i32 = 4;
pub const MAX_PAGES: usize = 40;
pub const MAX_PARTS: usize = 300;
pub const MAX_VALUES: usize = 200;
/// Steps in all of an app, and blocks inside each other.
pub const MAX_STEPS: usize = 5000;
pub const MAX_DEPTH: usize = 12;
pub const MAX_NAME: usize = 24;
pub const MAX_FILES: usize = 200;

/// A text in both languages. Without a Thai one the English one is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Both {
    pub en: String,
    pub th: String,
}

impl Both {
    pub fn new(en: &str, th: &str) -> Self {
        Self { en: en.into(), th: th.into() }
    }

    pub fn shown(&self, thai: bool) -> &str {
        if (thai || self.en.is_empty()) && !self.th.is_empty() { &self.th } else { &self.en }
    }
}

/// What belongs to a kind of part besides its name and place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
    Text,
    Items,
    /// Least, most and step.
    Range,
    /// The number at the start.
    Start,
    /// The switch at the start.
    On,
    /// Normal, bold, small or title; for a button, whether it is the main one.
    Look,
    Ink,
    File,
    Every,
    Enabled,
    Visible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Number,
    Text,
}

/// Something of a part that formulas can read, and steps can change if the last is set.
pub type Property = (&'static str, Type, bool);

macro_rules! kinds {
    ($($id:ident $word:literal $name:literal $size:expr, [$($t:ident)*], [$($event:literal)*], [$($prop:literal $ty:ident $w:literal)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Kind { $($id,)* }
        impl Kind {
            pub const ALL: &[Kind] = &[$(Kind::$id,)*];
            /// The word in project files, and the start of the names of new parts.
            pub fn word(self) -> &'static str { match self { $(Kind::$id => $word,)* } }
            /// In English, for `tr`.
            pub fn title(self) -> &'static str { match self { $(Kind::$id => $name,)* } }
            pub fn size(self) -> (i32, i32) { match self { $(Kind::$id => $size,)* } }
            pub fn has(self, t: Trait) -> bool { match self { $(Kind::$id => [$(Trait::$t),*].contains(&t),)* } }
            fn plain_events(self) -> &'static [&'static str] { match self { $(Kind::$id => &[$($event),*],)* } }
            /// What it has of its own; see [`Kind::properties`].
            fn own(self) -> &'static [Property] { match self { $(Kind::$id => &[$(($prop, Type::$ty, $w)),*],)* } }
        }
    };
}

kinds! {
    Label "label" "Label" (160, 24), [Text Look Ink Visible], [], ["text" Text true];
    Button "button" "Button" (120, 36), [Text Look Enabled Visible], ["When it is clicked"], ["text" Text true];
    Field "field" "Text field" (200, 60), [Text Enabled Visible], ["When it changes" "When Enter is pressed"], ["text" Text true];
    Area "area" "Large text" (240, 140), [Text Enabled Visible], ["When it changes"], ["text" Text true];
    Number "number" "Number field" (180, 60), [Text Range Start Enabled Visible], ["When it changes"], ["value" Number true];
    Check "check" "Check box" (180, 28), [Text On Enabled Visible], ["When it changes"], ["on" Number true "text" Text true];
    Switch "switch" "Switch" (180, 28), [Text On Enabled Visible], ["When it changes"], ["on" Number true "text" Text true];
    Slider "slider" "Slider" (200, 52), [Text Range Start Enabled Visible], ["When it changes"], ["value" Number true];
    Choice "choice" "Menu to choose from" (180, 60), [Text Items Start Enabled Visible], ["When it changes"], ["choice" Number true "chosen" Text false];
    List "list" "List" (220, 160), [Items Start Enabled Visible], ["When a row is chosen"], ["choice" Number true "chosen" Text false "count" Number false];
    Picture "picture" "Picture" (160, 120), [File Visible], ["When it is clicked"], ["file" Text true];
    Progress "progress" "Progress" (200, 20), [Start Visible], [], ["value" Number true];
    Timer "timer" "Timer" (44, 44), [Every On], ["Every time"], ["seconds" Number true "running" Number false];
    Menu "menu" "Menu in the title bar" (44, 44), [Text Items], [], [];
}

impl Kind {
    pub fn find(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.word() == word)
    }

    /// Everything that formulas can read of it.
    pub fn properties(self) -> Vec<Property> {
        let mut all = self.own().to_vec();
        if self.has(Trait::Visible) {
            all.push(("visible", Type::Number, true));
        }
        if self.has(Trait::Enabled) {
            all.push(("enabled", Type::Number, true));
        }
        all
    }

    /// Nothing of it is seen while the app runs.
    pub fn is_hidden(self) -> bool {
        matches!(self, Self::Timer | Self::Menu)
    }
}

pub const LOOKS: [&str; 4] = ["normal", "bold", "small", "title"];

/// Something on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub text: Both,
    /// Rows, choices or items of a menu, with `|` between them.
    pub items: Both,
    pub low: f64,
    pub high: f64,
    pub step: f64,
    pub start: f64,
    pub on: bool,
    /// Number in [`LOOKS`].
    pub look: usize,
    /// 0xRRGGBB, or the color of the theme.
    pub ink: Option<u32>,
    /// The picture: a path, or a file beside the project.
    pub file: String,
    pub every: f64,
    pub visible: bool,
    pub enabled: bool,
    /// The steps for each of [`Part::events`].
    pub events: Vec<Vec<Step>>,
}

impl Part {
    pub fn new(kind: Kind, name: String) -> Self {
        let (w, h) = kind.size();
        let mut p = Self {
            kind,
            name,
            x: 0,
            y: 0,
            w,
            h,
            text: Both::default(),
            items: Both::default(),
            low: 0.0,
            high: 100.0,
            step: 1.0,
            start: 0.0,
            on: false,
            look: 0,
            ink: None,
            file: String::new(),
            every: 1.0,
            visible: true,
            enabled: true,
            events: Vec::new(),
        };
        match kind {
            Kind::Label => p.text = Both::new("Text", "ข้อความ"),
            Kind::Button => p.text = Both::new("Button", "ปุ่ม"),
            Kind::Field => p.text = Both::new("Name", "ชื่อ"),
            Kind::Number => p.text = Both::new("Number", "จำนวน"),
            Kind::Check | Kind::Switch => p.text = Both::new("Choice", "ตัวเลือก"),
            Kind::Slider => p.text = Both::new("Value", "ค่า"),
            Kind::Choice => {
                (p.text, p.items, p.start) = (Both::new("Size", "ขนาด"), Both::new("Small|Medium|Large", "เล็ก|กลาง|ใหญ่"), 1.0);
            }
            Kind::List => p.items = Both::new("One|Two|Three", "หนึ่ง|สอง|สาม"),
            Kind::Progress => p.start = 40.0,
            Kind::Menu => (p.text, p.items) = (Both::new("File", "แฟ้ม"), Both::new("New|About", "ใหม่|เกี่ยวกับ")),
            Kind::Timer => p.on = true,
            _ => {}
        }
        p.events = vec![Vec::new(); p.events().len()];
        p
    }

    /// What can happen to it. For a menu that is each of its items, by its name.
    pub fn events(&self) -> Vec<String> {
        match self.kind {
            Kind::Menu => menu_items(&self.items.en).into_iter().map(str::to_owned).collect(),
            k => k.plain_events().iter().map(|e| (*e).to_owned()).collect(),
        }
    }

    /// Whatever changed the items of a menu: there are as many lists of steps as events.
    pub fn fit_events(&mut self) {
        let n = self.events().len();
        // Steps of items that are gone stay until the project is saved, for undo by typing.
        if self.events.len() < n {
            self.events.resize(n, Vec::new());
        }
    }
}

/// The items of a menu: `New|-|Close`. The line between them does not count.
pub fn menu_items(text: &str) -> Vec<&str> {
    text.split('|').map(str::trim).filter(|i| !i.is_empty() && *i != "-").collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    Text,
    List,
}

impl ValueKind {
    pub const WORDS: [&str; 3] = ["number", "text", "list"];

    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }

    pub fn find(word: &str) -> Option<Self> {
        [Self::Number, Self::Text, Self::List].into_iter().find(|k| k.word() == word)
    }
}

/// Something that the app keeps in mind while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub name: String,
    pub kind: ValueKind,
    /// What it is at the start; rows of a list with `|` between them.
    pub start: String,
}

/// One thing to do. What its fields mean is in [`crate::steps`].
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub what: crate::steps::What,
    pub fields: Vec<String>,
    pub inside: Vec<Step>,
    /// What to do otherwise, or when it failed.
    pub other: Vec<Step>,
}

impl Step {
    pub fn new(what: crate::steps::What, fields: &[&str]) -> Self {
        let mut all: Vec<String> = fields.iter().map(|f| (*f).to_owned()).collect();
        all.resize(what.fields().len(), String::new());
        Self { what, fields: all, inside: Vec::new(), other: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub name: String,
    /// On its tab, if the app has tabs.
    pub title: Both,
    pub parts: Vec<Part>,
    /// When the page opens.
    pub opens: Vec<Step>,
}

/// The picture of an app: a sign on a ground, or 16 by 16 squares drawn by hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// Number in [`crate::icon::SIGNS`].
    pub sign: usize,
    pub ground: u32,
    pub ink: u32,
    /// Row by row, 0xRRGGBB. Those that are not set show the ground.
    pub squares: Option<Vec<Option<u32>>>,
}

pub const SQUARES: usize = 16;

impl Default for Icon {
    fn default() -> Self {
        Self { sign: 0, ground: 0xd9_822b, ink: 0xff_ffff, squares: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The name of the program and of the app file.
    pub name: String,
    pub title: Both,
    pub summary: Both,
    pub version: String,
    /// One of `pkg::CATEGORIES`.
    pub category: String,
    pub icon: Icon,
    pub width: i32,
    pub height: i32,
    /// Tabs at the top change between the pages.
    pub tabs: bool,
    pub values: Vec<Value>,
    pub pages: Vec<Page>,
    /// Files beside the project that come with the app, besides its pictures.
    pub files: Vec<String>,
    /// When the app starts.
    pub starts: Vec<Step>,
    /// Procedures of the user, which the design never touches.
    pub own: String,
    /// The whole program, once the user has taken it over. The design then no longer counts.
    pub program: Option<String>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "my-app".into(),
            title: Both::new("My app", "แอปของฉัน"),
            summary: Both::new("Made with App Studio", "สร้างด้วยสตูดิโอสร้างแอป"),
            version: "1.0".into(),
            category: "utilities".into(),
            icon: Icon::default(),
            width: 400,
            height: 300,
            tabs: false,
            values: Vec::new(),
            pages: vec![Page { name: "main".into(), ..Page::default() }],
            files: Vec::new(),
            starts: Vec::new(),
            own: String::new(),
            program: None,
        }
    }
}

/// Where steps are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Starts,
    Opens(usize),
    /// Page, part and event.
    Event(usize, usize, usize),
}

impl Project {
    pub fn steps(&self, at: Place) -> Option<&Vec<Step>> {
        match at {
            Place::Starts => Some(&self.starts),
            Place::Opens(p) => Some(&self.pages.get(p)?.opens),
            Place::Event(p, i, e) => self.pages.get(p)?.parts.get(i)?.events.get(e),
        }
    }

    pub fn steps_mut(&mut self, at: Place) -> Option<&mut Vec<Step>> {
        match at {
            Place::Starts => Some(&mut self.starts),
            Place::Opens(p) => Some(&mut self.pages.get_mut(p)?.opens),
            Place::Event(p, i, e) => self.pages.get_mut(p)?.parts.get_mut(i)?.events.get_mut(e),
        }
    }

    /// Every list of steps, in the order of the program.
    pub fn places(&self) -> Vec<Place> {
        let mut all = vec![Place::Starts];
        for (p, page) in self.pages.iter().enumerate() {
            all.push(Place::Opens(p));
            for (i, part) in page.parts.iter().enumerate() {
                all.extend((0..part.events.len()).map(|e| Place::Event(p, i, e)));
            }
        }
        all
    }

    pub fn parts(&self) -> impl Iterator<Item = &Part> {
        self.pages.iter().flat_map(|p| &p.parts)
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.values.iter().find(|v| v.name.eq_ignore_ascii_case(name))
    }

    /// Whether something in the app is called this. Capital letters make no difference.
    pub fn is_taken(&self, name: &str) -> bool {
        self.part(name).is_some() || self.value(name).is_some() || self.pages.iter().any(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// `button1`, `button2`, …: the first that is free.
    pub fn free_name(&self, start: &str) -> String {
        let start = start.trim_end_matches(|c: char| c.is_ascii_digit());
        (1..).map(|n| format!("{start}{n}")).find(|n| !self.is_taken(n)).unwrap_or_default()
    }

    /// Why something cannot be called this, in English for `tr`.
    pub fn wrong_name(&self, name: &str, now: &str) -> Option<&'static str> {
        if name.is_empty() {
            Some("A name is needed.")
        } else if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            Some("Names have English letters and digits, and begin with a letter.")
        } else if name.len() > MAX_NAME {
            Some("The name is too long.")
        } else if crate::basic::is_reserved(name) {
            Some("This is a word of BASIC. Take another one.")
        } else if !name.eq_ignore_ascii_case(now) && self.is_taken(name) {
            Some("Something else is called that already.")
        } else {
            None
        }
    }

    /// Gives something another name, also in all formulas and steps.
    pub fn rename(&mut self, old: &str, new: &str) {
        for v in &mut self.values {
            if v.name == old {
                v.name = new.into();
            }
        }
        for p in &mut self.pages {
            if p.name == old {
                p.name = new.into();
            }
            for part in &mut p.parts {
                if part.name == old {
                    part.name = new.into();
                }
            }
        }
        self.each_steps(&mut |steps| rename_in(steps, old, new));
    }

    pub fn each_steps(&mut self, f: &mut dyn FnMut(&mut Vec<Step>)) {
        f(&mut self.starts);
        for p in &mut self.pages {
            f(&mut p.opens);
            p.parts.iter_mut().flat_map(|p| &mut p.events).for_each(&mut *f);
        }
    }

    /// Steps in all of it.
    pub fn count(&self) -> usize {
        self.places().into_iter().filter_map(|p| self.steps(p)).map(|s| count(s)).sum()
    }
}

pub fn count(steps: &[Step]) -> usize {
    steps.iter().map(|s| 1 + count(&s.inside) + count(&s.other)).sum()
}

pub fn rename_in(steps: &mut [Step], old: &str, new: &str) {
    for s in steps {
        let kinds = s.what.fields();
        for (f, k) in s.fields.iter_mut().zip(kinds) {
            if k.has_names() {
                *f = crate::formula::rename(f, old, new);
            }
        }
        rename_in(&mut s.inside, old, new);
        rename_in(&mut s.other, old, new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::What;

    #[test]
    fn menus_have_an_event_for_every_item() {
        assert_eq!(menu_items("New| - |Close|"), ["New", "Close"]);
        let mut m = Part::new(Kind::Menu, "menu1".into());
        assert_eq!((m.events().len(), m.events.len()), (2, 2));
        m.items.en.push_str("|More");
        m.fit_events();
        assert_eq!(m.events.len(), 3);
    }

    #[test]
    fn names_are_the_only_one_of_their_kind() {
        let mut p = Project::default();
        p.pages[0].parts.push(Part::new(Kind::Button, "button1".into()));
        p.values.push(Value { name: "count".into(), kind: ValueKind::Number, start: "0".into() });
        assert_eq!(p.free_name("button1"), "button2");
        assert_eq!(p.wrong_name("Button1", "x"), Some("Something else is called that already."));
        assert_eq!(p.wrong_name("Button1", "button1"), None);
        for bad in ["", "1a", "a b", "ก", "a_b", "print", "Window", "abcdefghijklmnopqrstuvwxyz"] {
            assert!(p.wrong_name(bad, "").is_some(), "{bad}");
        }
    }

    #[test]
    fn a_new_name_reaches_every_formula() {
        let mut p = Project::default();
        p.pages[0].parts.push(Part::new(Kind::Label, "total".into()));
        p.values.push(Value { name: "count".into(), kind: ValueKind::Number, start: "0".into() });
        let mut s = Step::new(What::If, &["count > 3 and \"count\" <> total.text"]);
        s.inside.push(Step::new(What::Set, &["total.text", "count"]));
        p.starts.push(s);
        p.rename("count", "clicks");
        p.rename("total", "sum");
        assert_eq!(p.starts[0].fields[0], "clicks > 3 and \"count\" <> sum.text");
        assert_eq!(p.starts[0].inside[0].fields, ["sum.text", "clicks"]);
        assert_eq!((p.count(), p.values[0].name.as_str()), (2, "clicks"));
    }
}
