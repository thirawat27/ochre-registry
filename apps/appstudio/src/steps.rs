//! The steps that can be chosen from menus: what they are called, and what they need to know.

/// What a field of a step holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// A value, or something of a part, that is changed.
    Place,
    /// A formula.
    Number,
    Text,
    Any,
    /// The name of one.
    Page,
    List,
    Timer,
    /// One of [`SOUNDS`].
    Sound,
    /// A procedure of the user's own code.
    Own,
    /// Words that stay as they are.
    Line,
}

impl Field {
    /// Whether names of parts and values are in it.
    pub fn has_names(self) -> bool {
        !matches!(self, Self::Sound | Self::Own | Self::Line)
    }

    pub fn is_formula(self) -> bool {
        matches!(self, Self::Number | Self::Text | Self::Any)
    }
}

pub const SOUNDS: [&str; 5] = ["click", "good", "bad", "bell", "tune"];

macro_rules! steps {
    ($($id:ident $word:literal $group:literal $says:literal [$($f:ident $hint:literal)*] $inside:literal $other:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum What { $($id,)* }
        impl What {
            pub const ALL: &[What] = &[$(What::$id,)*];
            /// The word in project files.
            pub fn word(self) -> &'static str { match self { $(What::$id => $word,)* } }
            /// Where it is in the menu.
            pub fn group(self) -> &'static str { match self { $(What::$id => $group,)* } }
            /// A sentence with `{0}` for the first field.
            pub fn says(self) -> &'static str { match self { $(What::$id => $says,)* } }
            pub fn fields(self) -> &'static [Field] { match self { $(What::$id => &[$(Field::$f),*],)* } }
            /// What each field is, in a few words.
            pub fn hints(self) -> &'static [&'static str] { match self { $(What::$id => &[$($hint),*],)* } }
            /// The titles of the two lists of steps in it, or nothing.
            pub fn inside(self) -> &'static str { match self { $(What::$id => $inside,)* } }
            pub fn other(self) -> &'static str { match self { $(What::$id => $other,)* } }
        }
    };
}

steps! {
    Set "set" "Values" "Set {0} to {1}" [Place "What" Any "New value"] "" "";
    Change "change" "Values" "Add {1} to {0}" [Place "What" Number "How much"] "" "";
    If "if" "Decisions" "If {0}" [Number "Condition"] "Then" "Otherwise";
    Ask "ask" "Decisions" "Ask: {0}" [Text "Question with yes and no"] "If the answer is yes" "If it is no";
    Repeat "repeat" "Decisions" "Repeat {0} times" [Number "How often"] "Each time" "";
    Count "count" "Decisions" "Count {0} from {1} to {2}" [Place "What counts" Number "From" Number "To"] "Each time" "";
    While "while" "Decisions" "Repeat while {0}" [Number "Condition"] "Each time" "";
    Leave "leave" "Decisions" "Stop repeating" [] "" "";
    Message "message" "Messages" "Show the message {0}" [Text "Text"] "" "";
    Toast "toast" "Messages" "Show {0} for a moment" [Text "Text"] "" "";
    Question "question" "Messages" "Ask for {0} and keep it in {1}" [Text "Question" Place "Where to"] "" "";
    OpenPage "page" "Pages" "Open the page {0}" [Page "Page"] "" "";
    Close "close" "Pages" "Close the app" [] "" "";
    Put "put" "Lists" "Add {1} to the list {0}" [List "List" Text "Row"] "" "";
    Take "take" "Lists" "Remove row {1} from the list {0}" [List "List" Number "Number of the row"] "" "";
    Replace "replace" "Lists" "Set row {1} of the list {0} to {2}" [List "List" Number "Number of the row" Text "New text"] "" "";
    Clear "clear" "Lists" "Empty the list {0}" [List "List"] "" "";
    Split "split" "Lists" "Fill the list {0} with the parts of {1} between {2}" [List "List" Text "Text" Text "What is between the parts"] "" "";
    Read "read" "Files" "Read the file {1} into {0}" [Place "Where to" Text "File"] "If that goes well" "If that fails";
    Write "write" "Files" "Write {1} into the file {0}" [Text "File" Text "Text"] "If that goes well" "If that fails";
    Remember "remember" "Files" "Remember {1} as {0}" [Text "Under which name" Any "What"] "" "";
    Recall "recall" "Files" "Get {1} back into {0}" [Place "Where to" Text "Under which name"] "If there is something" "If there is nothing yet";
    Fetch "fetch" "Internet" "Get the address {1} into {0}" [Place "Where to" Text "Address"] "If that goes well" "If that fails";
    Sound "sound" "Sound and programs" "Play the sound {0}" [Sound "Sound"] "" "";
    Start "start" "Sound and programs" "Start the program {0} with {1}" [Text "Program" Text "What it is given"] "" "";
    Open "open" "Sound and programs" "Open {0}" [Text "File, folder or https address"] "" "";
    Notify "notify" "Messages" "Notify: {0}" [Text "Text"] "" "";
    Pick "pick" "Files" "Let the user choose a file for {0}" [Place "Where to"] "If one is chosen" "If none is chosen";
    PickNew "pick-new" "Files" "Let the user choose where to save, for {0}" [Place "Where to"] "If one is chosen" "If none is chosen";
    TimerOn "timer-on" "Timers" "Start the timer {0}" [Timer "Timer"] "" "";
    TimerOff "timer-off" "Timers" "Stop the timer {0}" [Timer "Timer"] "" "";
    Own "own" "Your own code" "Do {0} from your own code" [Own "Name of the SUB"] "" "";
    Note "note" "Your own code" "Note: {0}" [Line "For people who read this"] "" "";
}

impl What {
    pub fn find(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|w| w.word() == word)
    }

    /// Whether [`What::Leave`] in it ends it.
    pub fn is_loop(self) -> bool {
        matches!(self, Self::Repeat | Self::Count | Self::While)
    }

    /// What the fields of a new step have in them.
    pub fn usual(self) -> &'static [&'static str] {
        match self {
            Self::Change | Self::Take => &["", "1"],
            Self::Message | Self::Toast => &["\"Hello\""],
            Self::Ask => &["\"Are you sure?\""],
            Self::Question => &["\"What is your name?\""],
            Self::Repeat => &["10"],
            Self::Count => &["", "1", "10"],
            Self::Split => &["", "", "\",\""],
            Self::Read => &["", "\"/home/Documents/note.txt\""],
            Self::Write => &["\"/home/Documents/note.txt\"", ""],
            Self::Fetch => &["", "\"https://example.com/\""],
            Self::Sound => &["good"],
            Self::Start => &["\"calc\"", "\"\""],
            Self::Open => &["\"https://example.com/\""],
            Self::Notify => &["\"Done\""],
            _ => &[],
        }
    }
}

/// The groups in the order of the menu.
pub fn groups() -> Vec<&'static str> {
    let mut all = Vec::new();
    for w in What::ALL {
        if !all.contains(&w.group()) {
            all.push(w.group());
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_name_every_field() {
        for w in What::ALL {
            assert_eq!(w.fields().len(), w.hints().len());
            for i in 0..w.fields().len() {
                assert!(w.says().contains(&format!("{{{i}}}")), "{}", w.word());
            }
            assert!(w.usual().len() <= w.fields().len());
            assert_eq!(What::find(w.word()), Some(*w));
        }
        assert_eq!(groups().len(), 10);
    }
}
