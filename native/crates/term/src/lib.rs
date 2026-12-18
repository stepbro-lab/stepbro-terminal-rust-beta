mod colors;
mod hints;
pub mod keys;
mod remote;
mod view;

pub use colors::Palette;
pub use keys::Agent;
pub use remote::{Feeder, Remote, Request, config};
pub use alacritty_terminal::vte::ansi::CursorShape;
pub use view::{PADDING, Settings, TerminalEvent, TerminalView, set_icon_fonts};
