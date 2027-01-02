//! Turns user input into the bytes a program expects. Nothing here depends on the window
//! system.

pub mod bindings;
pub mod ime;
pub mod keyboard;
pub mod mouse;
pub mod paste;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}
