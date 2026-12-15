//! Application themes (SET-14…17, plan §6.12): format, inheritance, validation
//! and palette resolution. No GPUI and no disk access: the caller reads
//! `config/themes/*.json`, watches the folder and maps a [`Palette`] onto the
//! widgets.
//!
//! ```
//! use bc_theme::{Appearance, Source, ThemeStore, Token};
//!
//! let mut store = ThemeStore::new();
//! let problems = store.reload([Source::new(
//!     "mine.json",
//!     r##"{"version":1,"id":"mine","name":"Mine","extends":"builtin.dark",
//!         "tokens":{"background":"#101820"}}"##,
//! )]);
//! assert!(problems.is_empty());
//! store.select(Appearance::Dark, "mine").unwrap();
//! let canvas = store.palette(Appearance::Dark).color(Token::Background);
//! assert_eq!(canvas.to_string(), "#101820");
//! ```
//!
//! Token names follow the GPUI Kit 0.13.0 theme keys where one exists; the
//! application's own roles start with `app.`. The built-in palettes reproduce
//! `bc-ui/src/theme.rs`. Fields of its `Palette` map to tokens as follows:
//!
//! | Field | Token |
//! |---|---|
//! | `canvas` / `sidebar` / `card` | `background` / `sidebar.background` / `popover.background` |
//! | `message_surface` / `code_background` | `app.chat.user.background` / `app.code.background` |
//! | `text` / `text_muted` / `secondary_label` | `foreground` / `muted.foreground` / `app.text.secondary` |
//! | `border` / `input` | `border` / `input.border` |
//! | `control` / `control_hover` | `muted.background` / `secondary.hover.background` |
//! | `row_hover` / `row_selected` | `list.hover.background` / `list.active.background` |
//! | `accent` / `accent_foreground` | `primary.background` / `primary.foreground` |
//! | `error` / `error_foreground` | `danger.background` / `app.status.error.foreground` |
//! | `warning` / `warning_foreground` / `warning_surface` | `warning.background` / `app.status.warning.foreground` / `app.status.warning.background` |
//! | `success` / `success_foreground` | `success.background` / `app.status.success.foreground` |
//!
//! GPUI's `danger.foreground` is the text *on* a danger fill, which is why the
//! red status text has its own `app.status.error.foreground`.

mod builtin;
mod color;
mod error;
mod json;
mod palette;
mod schema;
mod store;
mod theme;
mod token;
pub mod vscode;

pub use color::Color;
pub use error::{Diagnostic, ErrorKind};
pub use json::parse as parse_json;
pub use palette::{Appearance, Palette, Typography};
pub use schema::schema;
/// The value type of [`parse_json`], so that callers need no JSON crate of their own.
pub use serde_json::Value as Json;
pub use store::{ThemeInfo, ThemeStore};
pub use theme::{BUILTIN_DARK, BUILTIN_LIGHT, FORMAT_VERSION, Overrides, Source};
pub use token::Token;
