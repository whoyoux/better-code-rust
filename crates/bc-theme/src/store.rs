//! Catalog of loaded themes and the last good palette of each appearance.
use std::collections::{BTreeMap, BTreeSet};

use crate::palette::Layer;
use crate::theme::{BUILTIN_DARK, BUILTIN_LIGHT, Rejected, ThemeFile, parse_file};
use crate::{Appearance, Diagnostic, ErrorKind, Overrides, Palette, Source};

/// An entry for the theme picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    pub appearance: Appearance,
    /// `None` for built-in themes.
    pub source: Option<String>,
}

#[derive(Clone, Debug)]
struct Resolved {
    info: ThemeInfo,
    layer: Layer,
}

#[derive(Clone, Debug)]
struct Slot {
    /// The wanted theme, which may be unavailable at the moment.
    selected: String,
    /// Last successfully resolved theme, without overrides.
    base: Layer,
    palette: Palette,
}

impl Slot {
    fn new(appearance: Appearance) -> Self {
        Self {
            selected: builtin_id(appearance).into(),
            base: Layer::default(),
            palette: Palette::builtin(appearance),
        }
    }
}

/// Holds the themes selected for the dark and light appearance. A broken or
/// deleted file never replaces a palette: the last good one stays until the
/// theme resolves again or another one is selected. This memory does not
/// survive a restart, after which the built-in palette is the fallback.
#[derive(Clone, Debug)]
pub struct ThemeStore {
    themes: BTreeMap<String, Resolved>,
    overrides: Overrides,
    dark: Slot,
    light: Slot,
    revision: u64,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeStore {
    /// Built-in themes only.
    pub fn new() -> Self {
        Self {
            themes: builtins(),
            overrides: Overrides::default(),
            dark: Slot::new(Appearance::Dark),
            light: Slot::new(Appearance::Light),
            revision: 0,
        }
    }

    /// Replaces the catalog with all current theme files. A rejected file does
    /// not affect themes that do not extend it. Returns every problem,
    /// including a selected theme that is no longer usable.
    pub fn reload(&mut self, sources: impl IntoIterator<Item = Source>) -> Vec<Diagnostic> {
        let mut problems = Vec::new();
        let mut files: BTreeMap<String, Vec<ThemeFile>> = BTreeMap::new();
        // Ids declared by files that were rejected.
        let mut broken = BTreeSet::new();
        for source in sources {
            match parse_file(&source) {
                Ok(file) => files.entry(file.id.clone()).or_default().push(file),
                Err(Rejected { id, diagnostics }) => {
                    broken.extend(id);
                    problems.extend(diagnostics);
                }
            }
        }

        // Which of two equal ids is meant is unknown, so reject both.
        let mut unique = BTreeMap::new();
        for (id, mut same) in files {
            if same.len() == 1 {
                unique.extend(same.pop().map(|file| (id, file)));
                continue;
            }
            same.sort_by(|a, b| a.source.cmp(&b.source));
            let names: Vec<_> = same.iter().map(|f| f.source.as_str()).collect();
            let message = format!(
                "Identyfikator \"{id}\" powtarza się w: {}.",
                names.join(", ")
            );
            problems.extend(same.iter().map(|file| {
                Diagnostic::new(&file.source, "id", ErrorKind::DuplicateId, message.clone())
            }));
            broken.insert(id);
        }

        self.themes = builtins();
        for (id, file) in &unique {
            match resolve(file, &unique, &broken) {
                Ok(theme) => {
                    self.themes.insert(id.clone(), theme);
                }
                Err(problem) => problems.push(problem),
            }
        }

        for appearance in [Appearance::Dark, Appearance::Light] {
            if let Err(problem) = self.apply(appearance) {
                problems.push(problem);
            }
        }
        problems
    }

    /// Sets the wanted theme of one appearance. On error the previous palette
    /// stays, and a later [`reload`](Self::reload) applies the theme once it
    /// is usable, so a saved selection can be restored before its file is fine.
    pub fn select(&mut self, appearance: Appearance, id: &str) -> Result<(), Diagnostic> {
        self.slot_mut(appearance).selected = id.into();
        self.apply(appearance)
    }

    /// The palette a theme would give, without changing anything. To cancel a
    /// preview show [`palette`](Self::palette) again.
    pub fn preview(&self, id: &str) -> Result<Palette, Diagnostic> {
        let theme = self.theme(id)?;
        let mut layer = theme.layer.clone();
        layer.merge(&self.overrides.0);
        Ok(Palette::resolve(theme.info.appearance, &layer))
    }

    pub fn set_overrides(&mut self, overrides: Overrides) {
        self.overrides = overrides;
        self.publish(Appearance::Dark);
        self.publish(Appearance::Light);
    }

    pub fn palette(&self, appearance: Appearance) -> &Palette {
        &self.slot(appearance).palette
    }

    pub fn selected(&self, appearance: Appearance) -> &str {
        &self.slot(appearance).selected
    }

    /// Grows whenever a published palette changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Usable themes, built-in ones included, ordered by id.
    pub fn themes(&self) -> impl Iterator<Item = &ThemeInfo> {
        self.themes.values().map(|theme| &theme.info)
    }

    fn slot(&self, appearance: Appearance) -> &Slot {
        match appearance {
            Appearance::Dark => &self.dark,
            Appearance::Light => &self.light,
        }
    }

    fn slot_mut(&mut self, appearance: Appearance) -> &mut Slot {
        match appearance {
            Appearance::Dark => &mut self.dark,
            Appearance::Light => &mut self.light,
        }
    }

    fn theme(&self, id: &str) -> Result<&Resolved, Diagnostic> {
        self.themes.get(id).ok_or_else(|| {
            Diagnostic::new(
                "",
                "",
                ErrorKind::Unavailable,
                format!("Motyw \"{id}\" jest niedostępny."),
            )
        })
    }

    fn apply(&mut self, appearance: Appearance) -> Result<(), Diagnostic> {
        let kept = format!(
            "Zachowano poprzednią paletę. Można wybrać \"{}\".",
            builtin_id(appearance)
        );
        let theme = self
            .theme(&self.slot(appearance).selected)
            .map_err(|mut problem| {
                problem.message = format!("{} {kept}", problem.message);
                problem
            })?;
        if theme.info.appearance != appearance {
            return Err(Diagnostic::new(
                theme.info.source.as_deref().unwrap_or_default(),
                "extends",
                ErrorKind::WrongAppearance,
                format!(
                    "Motyw \"{}\" nie pasuje do tego trybu (jasny/ciemny). {kept}",
                    theme.info.id
                ),
            ));
        }
        let base = theme.layer.clone();
        self.slot_mut(appearance).base = base;
        self.publish(appearance);
        Ok(())
    }

    fn publish(&mut self, appearance: Appearance) {
        let mut layer = self.slot(appearance).base.clone();
        layer.merge(&self.overrides.0);
        let palette = Palette::resolve(appearance, &layer);
        if self.slot(appearance).palette != palette {
            self.slot_mut(appearance).palette = palette;
            self.revision += 1;
        }
    }
}

fn builtin_id(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::Dark => BUILTIN_DARK,
        Appearance::Light => BUILTIN_LIGHT,
    }
}

fn builtins() -> BTreeMap<String, Resolved> {
    [(Appearance::Dark, "Ciemny"), (Appearance::Light, "Jasny")]
        .map(|(appearance, name)| {
            let id = builtin_id(appearance).to_owned();
            let info = ThemeInfo {
                id: id.clone(),
                name: name.into(),
                appearance,
                source: None,
            };
            let layer = Layer::default();
            (id, Resolved { info, layer })
        })
        .into()
}

/// Walks `extends` up to a built-in theme and merges the chain root first.
fn resolve(
    file: &ThemeFile,
    files: &BTreeMap<String, ThemeFile>,
    broken: &BTreeSet<String>,
) -> Result<Resolved, Diagnostic> {
    let fail = |kind, message| Err(Diagnostic::new(&file.source, "extends", kind, message));
    let mut chain = vec![file];
    let appearance = loop {
        let base = chain[chain.len() - 1].extends.as_str();
        match base {
            BUILTIN_DARK => break Appearance::Dark,
            BUILTIN_LIGHT => break Appearance::Light,
            _ => {}
        }
        if chain.iter().any(|seen| seen.id == base) {
            let mut ids: Vec<_> = chain.iter().map(|f| f.id.as_str()).collect();
            ids.push(base);
            return fail(
                ErrorKind::Cycle,
                format!("Cykl dziedziczenia: {}.", ids.join(" → ")),
            );
        }
        match files.get(base) {
            Some(parent) => chain.push(parent),
            None if broken.contains(base) => {
                return fail(
                    ErrorKind::InvalidBase,
                    format!("Baza \"{base}\" zawiera błędy."),
                );
            }
            None => return fail(ErrorKind::MissingBase, format!("Brak bazy \"{base}\".")),
        }
    };
    let mut layer = Layer::default();
    for link in chain.iter().rev() {
        layer.merge(&link.layer);
    }
    Ok(Resolved {
        info: ThemeInfo {
            id: file.id.clone(),
            name: file.name.clone(),
            appearance,
            source: Some(file.source.clone()),
        },
        layer,
    })
}
