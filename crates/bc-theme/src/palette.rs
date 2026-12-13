use std::collections::HashMap;

use crate::{Color, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

/// Fonts set by the theme. A missing family means the platform default.
#[derive(Clone, Debug, PartialEq)]
pub struct Typography {
    pub font_family: Option<String>,
    pub font_size: f32,
    pub mono_font_family: Option<String>,
    pub mono_font_size: f32,
}

/// Explicit values of one theme, a whole inheritance chain or the overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layer {
    pub colors: HashMap<Token, Color>,
    pub font_family: Option<String>,
    pub font_size: Option<f32>,
    pub mono_font_family: Option<String>,
    pub mono_font_size: Option<f32>,
}

impl Layer {
    /// Values set in `top` win.
    pub(crate) fn merge(&mut self, top: &Layer) {
        self.colors.extend(top.colors.iter().map(|(t, c)| (*t, *c)));
        for (mine, theirs) in [
            (&mut self.font_family, &top.font_family),
            (&mut self.mono_font_family, &top.mono_font_family),
        ] {
            if theirs.is_some() {
                mine.clone_from(theirs);
            }
        }
        self.font_size = top.font_size.or(self.font_size);
        self.mono_font_size = top.mono_font_size.or(self.mono_font_size);
    }
}

/// A complete set of colors: every [`Token`] has a value.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    appearance: Appearance,
    colors: Vec<Color>,
    typography: Typography,
}

impl Palette {
    pub fn builtin(appearance: Appearance) -> Self {
        Self::resolve(appearance, &Layer::default())
    }

    pub(crate) fn resolve(appearance: Appearance, layer: &Layer) -> Self {
        Self {
            appearance,
            colors: Token::ALL
                .iter()
                .map(|&token| value(token, appearance, layer).0)
                .collect(),
            typography: Typography {
                font_family: layer.font_family.clone(),
                font_size: layer.font_size.unwrap_or(14.),
                mono_font_family: layer.mono_font_family.clone(),
                mono_font_size: layer.mono_font_size.unwrap_or(13.),
            },
        }
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    pub fn color(&self, token: Token) -> Color {
        // Variants are declared in the order of `Token::ALL`.
        self.colors[token as usize]
    }

    pub fn typography(&self) -> &Typography {
        &self.typography
    }
}

/// The color and whether it differs from the built-in because of the layer.
/// The `follows` graph is fixed and acyclic.
fn value(token: Token, appearance: Appearance, layer: &Layer) -> (Color, bool) {
    if let Some(&color) = layer.colors.get(&token) {
        return (color, true);
    }
    if let Some((source, derive)) = token.follows() {
        let (color, changed) = value(source, appearance, layer);
        if changed {
            return (derive.apply(color, appearance), true);
        }
    }
    (token.builtin(appearance), false)
}
