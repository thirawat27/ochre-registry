//! Shows source code with colors and lets the user write in it. The text itself is the `Buffer` of
//! Notepad. Code Editor, API Client and Database Browser use it.

pub mod colors;
mod view;

pub use colors::{Colors, Language};
pub use notepad::buffer::{Buffer, Pos, Wanted, pos};
pub use view::{SIZE, View, layout};
