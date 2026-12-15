//! Every text the user can read, in English and Polish (SET-13).
//!
//! A text is a function in the module named after the crate that shows it,
//! for example `bc_i18n::ui::settings()`. [`messages!`] requires both
//! languages, so a missing translation does not compile. A new language is a
//! new [`Lang`] variant and one more arm per text.
//!
//! The language is one value for the whole process: errors made below the UI
//! use it too. Text is made in the language current at that moment, so call
//! these functions while drawing instead of keeping their result.
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Defines texts. Three forms:
///
/// ```ignore
/// close => { en: "Close", pl: "Zamknij" }
/// version_ready(version) => { en: "Version {version} is ready.", pl: "…" }
/// // `n: u64` picks the form: one/other in English, one/few/many in Polish.
/// days(n) => plural { en: ["{n} day", "{n} days"], pl: ["{n} dzień", "{n} dni", "{n} dni"] }
/// ```
macro_rules! messages {
    ($($(#[$meta:meta])* $name:ident $(($($arg:ident),+))? => $($plural:ident)? { $($body:tt)* })*) => {
        $(messages!(@one [$(#[$meta])*] $name [$($($arg)+)?] [$($plural)?] $($body)*);)*
    };
    (@one [$($meta:tt)*] $name:ident [] [] en: $en:literal, pl: $pl:literal $(,)?) => {
        $($meta)*
        pub fn $name() -> &'static str {
            match $crate::lang() {
                $crate::Lang::English => $en,
                $crate::Lang::Polish => $pl,
            }
        }
    };
    (@one [$($meta:tt)*] $name:ident [$($arg:ident)+] [] en: $en:literal, pl: $pl:literal $(,)?) => {
        $($meta)*
        pub fn $name($($arg: impl std::fmt::Display),+) -> String {
            match $crate::lang() {
                $crate::Lang::English => format!($en),
                $crate::Lang::Polish => format!($pl),
            }
        }
    };
    (@one [$($meta:tt)*] $name:ident [$n:ident] [plural]
        en: [$one:literal, $other:literal],
        pl: [$jeden:literal, $kilka:literal, $wiele:literal] $(,)?) => {
        $($meta)*
        pub fn $name($n: u64) -> String {
            match ($crate::lang(), $crate::plural($n)) {
                ($crate::Lang::English, $crate::Plural::One) => format!($one),
                ($crate::Lang::English, _) => format!($other),
                ($crate::Lang::Polish, $crate::Plural::One) => format!($jeden),
                ($crate::Lang::Polish, $crate::Plural::Few) => format!($kilka),
                ($crate::Lang::Polish, $crate::Plural::Many) => format!($wiele),
            }
        }
    };
}

pub mod agent;
pub mod app;
pub mod engine;
pub mod platform;
pub mod store;
pub mod theme;
pub mod ui;
pub mod update;

/// A language of the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    /// Used until the user chooses otherwise, whatever the system's language.
    #[default]
    English,
    Polish,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::English, Lang::Polish];

    /// The language's own name, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Lang::English => "English",
            Lang::Polish => "Polski",
        }
    }

    /// The code stored in `settings.json`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::English => "en",
            Lang::Polish => "pl",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::English as u8);

thread_local! {
    static SCOPED: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language of texts made now.
pub fn lang() -> Lang {
    SCOPED.get().unwrap_or_else(|| {
        if CURRENT.load(Ordering::Relaxed) == Lang::Polish as u8 {
            Lang::Polish
        } else {
            Lang::English
        }
    })
}

/// Changes the language of the whole process.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// Runs `f` with `lang` on this thread only. For tests, which share a process.
pub fn with_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED.set(self.0);
        }
    }
    let _restore = Restore(SCOPED.replace(Some(lang)));
    f()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plural {
    One,
    /// Polish 2–4, 22–24, …, but not 12–14. English has no such form.
    Few,
    Many,
}

fn plural(n: u64) -> Plural {
    match (n, n % 10, n % 100) {
        (1, ..) => Plural::One,
        (_, 2..=4, 0..=11 | 15..) => Plural::Few,
        _ => Plural::Many,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    messages! {
        plain => { en: "Close", pl: "Zamknij" }
        named(name) => { en: "Open {name}", pl: "Otwórz {name}" }
        chats(n) => plural {
            en: ["{n} chat", "{n} chats"],
            pl: ["{n} rozmowa", "{n} rozmowy", "{n} rozmów"],
        }
    }

    #[test]
    fn english_is_the_default_and_a_scope_ends() {
        assert_eq!(plain(), "Close");
        assert_eq!(with_lang(Lang::Polish, plain), "Zamknij");
        assert_eq!(named("x"), "Open x");
        assert_eq!(with_lang(Lang::Polish, || named("x")), "Otwórz x");
        assert_eq!(plain(), "Close");
    }

    #[test]
    fn counts_take_the_right_form() {
        let english = |n| with_lang(Lang::English, || chats(n));
        assert_eq!(
            [english(0), english(1), english(2)],
            ["0 chats", "1 chat", "2 chats"]
        );
        for (n, word) in [
            (0, "rozmów"),
            (1, "rozmowa"),
            (2, "rozmowy"),
            (4, "rozmowy"),
            (5, "rozmów"),
            (12, "rozmów"),
            (14, "rozmów"),
            (21, "rozmów"),
            (22, "rozmowy"),
            (112, "rozmów"),
            (102, "rozmowy"),
        ] {
            assert_eq!(with_lang(Lang::Polish, || chats(n)), format!("{n} {word}"));
        }
    }

    #[test]
    fn codes_round_trip() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("de"), None);
    }
}
