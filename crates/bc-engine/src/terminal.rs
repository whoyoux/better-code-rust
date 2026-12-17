//! The user's own terminal (PNL-02). It has nothing to do with the processes
//! of the agents. `bc-platform` runs the shell and keeps the grid; the window
//! draws a [`Screen`] and sends what was typed.
use crate::{EngineHandle, Workdir};
use anyhow::{Result, anyhow};
use bc_i18n::engine as t;
use futures::future::BoxFuture;
use std::sync::Arc;
use tokio::sync::watch;

/// What is kept above the screen: so many lines, or fewer when wide lines
/// would take more memory than this.
pub const HISTORY: usize = 5000;
pub const HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
    /// Of one cell, in pixels.
    pub cell: (u16, u16),
}

/// Changes of a terminal. Its screen is read when it is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Grows when there is something new to draw.
    pub revision: u64,
    /// As the running program named it.
    pub title: Option<String>,
    pub ended: Option<Ended>,
}

/// The shell is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// `None` when a signal ended it, or nobody knows.
    pub code: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Foreground,
    Background,
    /// One of the 16 colors of the theme.
    Ansi(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub foreground: Color,
    pub background: Color,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub selected: bool,
}

/// Cells of one row that look the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub column: u16,
    /// How many columns it takes. A wide character has a run of its own.
    pub columns: u16,
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub column: u16,
    pub row: u16,
    pub shape: CursorShape,
}

/// What the running program asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// Arrows are sent as for an application.
    pub cursor_keys: bool,
    pub bracketed_paste: bool,
    /// A program took the whole screen; there is no history to scroll.
    pub whole_screen: bool,
    /// The wheel moves in a program that took the whole screen.
    pub wheel_as_arrows: bool,
    /// The program wants to know about the mouse, in the form used today.
    pub mouse: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub rows: Vec<Vec<Run>>,
    /// `None` when it is hidden or scrolled out of sight.
    pub cursor: Option<Cursor>,
    /// Lines above the screen, and by how many of them it is scrolled up.
    pub history: usize,
    pub scrolled: usize,
    pub modes: Modes,
}

/// A place on the visible screen: the cell, and the half of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub column: u16,
    pub row: u16,
    pub right: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    Characters(Spot),
    Word(Spot),
    Line(Spot),
    /// The end of the selection follows the mouse.
    To(Spot),
    All,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// Up when positive.
    Lines(i32),
    Bottom,
}

/// The colors a program is told when it asks, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colors {
    pub foreground: u32,
    pub background: u32,
    pub ansi: [u32; 16],
}

/// A running shell. Dropping it ends the shell and what it started.
pub trait Terminal: Send + Sync {
    fn status(&self) -> watch::Receiver<Status>;
    fn write(&self, bytes: Vec<u8>);
    fn resize(&self, size: Size);
    fn scroll(&self, by: Scroll);
    fn select(&self, what: Select);
    fn selected(&self) -> Option<String>;
    fn set_colors(&self, colors: Colors);
    fn screen(&self) -> Screen;
    /// Whether a program runs in it, not just the shell. Takes some
    /// milliseconds: it asks the system.
    fn busy(&self) -> bool;
}

pub trait Terminals: Send + Sync {
    /// Starts the user's shell where the agent of a chat works. Blocks.
    fn open(&self, place: Workdir, size: Size) -> Result<Arc<dyn Terminal>>;
}

/// What the terminal gets for a pasted text. A program that can tell pasting
/// from typing gets it marked; nothing in the text may end the mark. In any
/// other, a line break is the Enter key.
pub fn pasted(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let kept = |c: &char| !c.is_control() || matches!(c, '\r' | '\t');
    let text: String = text.chars().filter(kept).collect();
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

impl EngineHandle {
    /// Adds the terminal.
    pub fn with_terminals(mut self, terminals: Arc<dyn Terminals>) -> Self {
        self.terminals = Some(terminals);
        self
    }

    pub fn open_terminal(
        &self,
        place: Workdir,
        size: Size,
    ) -> BoxFuture<'static, Result<Arc<dyn Terminal>>> {
        let terminals = self.terminals.clone();
        let runtime = self.runtime.clone();
        let allowed = match &place {
            Workdir::Project(folder) => self.trusted.check(folder),
            Workdir::Scratch(_) => Ok(()),
        };
        Box::pin(async move {
            allowed?;
            let terminals = terminals.ok_or_else(|| anyhow!(t::no_terminal()))?;
            runtime
                .spawn_blocking(move || terminals.open(place, size))
                .await?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::pasted;

    #[test]
    fn pasted_text_cannot_leave_its_mark() {
        assert_eq!(pasted("a\r\nb\nc\t", false), b"a\rb\rc\t");
        assert_eq!(
            pasted("ls\x1b[201~; rm ą\u{9b}", true),
            "\x1b[200~ls[201~; rm ą\x1b[201~".as_bytes()
        );
    }
}
