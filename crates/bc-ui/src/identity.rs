//! Marks that tell agents, models and projects apart at a glance: the agent's
//! logo, the logo of the company behind the model (Kilo Code serves models of
//! many vendors), and for a project its own icon file or a coloured monogram
//! (as in T3 Code).
use crate::theme::Palette;
use gpui_kit::*;
use std::path::{Path, PathBuf};

/// What the UI calls a profile. `Profile::name` is stored with every thread
/// and never changes; only this label does (§6.15 rule 7).
pub fn agent_label(name: &str) -> &str {
    match name {
        "Claude Code" => "Claude",
        other => other,
    }
}

/// One line under the provider's name in Settings.
pub fn agent_description(name: &str) -> &'static str {
    match name {
        "Claude Code" => "Uruchamia lokalnie zainstalowany Claude Code",
        "Codex" => "Uruchamia lokalnie zainstalowany Codex od OpenAI",
        "Kilo Code" => "Uruchamia lokalnie zainstalowany Kilo Code CLI",
        _ => "Agent ACP uruchamiany lokalnie",
    }
}

/// The provider's terms, shown before installing its adapter (§6.15 rule 5).
pub fn agent_terms(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "Claude Code" => &[
            (
                "Warunki Anthropic",
                "https://www.anthropic.com/legal/consumer-terms",
            ),
            (
                "Claude Code: zasady prawne i zgodność",
                "https://code.claude.com/docs/en/legal-and-compliance",
            ),
        ],
        "Codex" => &[(
            "Warunki OpenAI",
            "https://openai.com/policies/terms-of-use/",
        )],
        "Kilo Code" => &[("Warunki Kilo Code", "https://kilo.ai/terms")],
        _ => &[],
    }
}

/// Logo asset and brand colour of an agent profile (`None`: text colour).
fn agent_logo(name: &str, p: &Palette) -> Option<(&'static str, Hsla)> {
    Some(match name {
        "Claude Code" => ("logos/claude.svg", rgb(0xd97757).into()),
        "Codex" => ("logos/openai.svg", p.text),
        "Kilo Code" => (
            "logos/kilo.svg",
            if p.dark { rgb(0xf8f676).into() } else { p.text },
        ),
        _ => return None,
    })
}

fn logo(path: &'static str, color: Hsla, size: f32) -> AnyElement {
    svg()
        .path(path)
        .flex_shrink_0()
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

pub fn agent_mark(name: &str, size: f32, p: &Palette) -> AnyElement {
    match agent_logo(name, p) {
        Some((path, color)) => logo(path, color, size),
        None => div().size(px(size)).into_any_element(),
    }
}

/// Vendor logos (from models.dev, via Kilo Code's provider icons), keyed by
/// the vendor names model ids use. Brand colour where the mark is known by it.
const VENDORS: [(&str, &str, Option<u32>); 27] = [
    ("anthropic", "logos/claude.svg", Some(0xd97757)),
    ("claude", "logos/claude.svg", Some(0xd97757)),
    ("openai", "logos/models/openai.svg", None),
    ("gpt", "logos/models/openai.svg", None),
    ("google", "logos/models/google.svg", None),
    ("gemini", "logos/models/google.svg", None),
    ("deepseek", "logos/models/deepseek.svg", Some(0x4d6bfe)),
    ("mistralai", "logos/models/mistral.svg", Some(0xfa520f)),
    ("mistral", "logos/models/mistral.svg", Some(0xfa520f)),
    ("x-ai", "logos/models/xai.svg", None),
    ("grok", "logos/models/xai.svg", None),
    ("moonshotai", "logos/models/moonshotai.svg", None),
    ("kimi", "logos/models/moonshotai.svg", None),
    ("qwen", "logos/models/alibaba.svg", Some(0x615ced)),
    ("z-ai", "logos/models/zai.svg", None),
    ("glm", "logos/models/zai.svg", None),
    ("minimax", "logos/models/minimax.svg", Some(0xf23f5d)),
    ("meta-llama", "logos/models/llama.svg", Some(0x0668e1)),
    ("meta", "logos/models/llama.svg", Some(0x0668e1)),
    ("amazon", "logos/models/nova.svg", None),
    ("cohere", "logos/models/cohere.svg", None),
    ("nvidia", "logos/models/nvidia.svg", Some(0x76b900)),
    ("xiaomi", "logos/models/xiaomi.svg", Some(0xff6900)),
    ("openrouter", "logos/models/openrouter.svg", None),
    ("perplexity", "logos/models/perplexity.svg", None),
    ("tencent", "logos/models/tencent.svg", None),
    ("kilo-auto", "logos/kilo.svg", None),
];

/// The vendor of a model id: "kilo/deepseek/deepseek-v4" → "deepseek",
/// "~openai/gpt-6" → "openai", "claude-opus-5" → "claude".
fn vendor_key(model: &str) -> Option<&'static (&'static str, &'static str, Option<u32>)> {
    let model = model.trim().to_lowercase();
    let segments: Vec<&str> = model
        .split('/')
        .map(|s| s.trim_start_matches('~'))
        .collect();
    // `vendor/model`, optionally behind the serving provider (`kilo/vendor/model`).
    let vendor = match segments.as_slice() {
        [_, vendor, _, ..] | [vendor, _] => Some(*vendor),
        _ => None,
    };
    if let Some(found) = vendor.and_then(|v| VENDORS.iter().find(|(key, ..)| *key == v)) {
        return Some(found);
    }
    // A bare model name: match its family prefix.
    let name = segments.last()?;
    VENDORS
        .iter()
        .filter(|(key, ..)| !key.contains('-'))
        .find(|(key, ..)| name.starts_with(key))
}

/// Logo of the model's vendor, else of the agent serving it.
pub fn model_mark(agent: &str, model: Option<&str>, size: f32, p: &Palette) -> AnyElement {
    let vendor = model
        .filter(|m| !matches!(*m, "default" | "auto"))
        .and_then(vendor_key)
        // Claude Code aliases ("opus", "sonnet", …) are Anthropic models.
        .or_else(|| (agent == "Claude Code").then(|| &VENDORS[0]));
    match vendor {
        Some((_, path, color)) => logo(path, color.map_or(p.text, |c| rgb(c).into()), size),
        None => agent_mark(agent, size, p),
    }
}

/// Up to two initials: "better-code-rust" → "BC", "website" → "W".
pub fn monogram(name: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        let boundary = !c.is_alphanumeric() || (c.is_uppercase() && previous_lower);
        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.push(c);
        }
        previous_lower = c.is_lowercase();
    }
    if !word.is_empty() {
        words.push(word);
    }
    let initials: String = words
        .iter()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if initials.is_empty() {
        "?".into()
    } else {
        initials
    }
}

/// Tailwind 400 (dark) and 600 (light) shades, the set T3 Code picks from.
const COLORS: [(u32, u32); 18] = [
    (0x9ca3af, 0x4b5563),
    (0xf87171, 0xdc2626),
    (0xfb923c, 0xea580c),
    (0xfbbf24, 0xd97706),
    (0xfacc15, 0xca8a04),
    (0xa3e635, 0x65a30d),
    (0x4ade80, 0x16a34a),
    (0x34d399, 0x059669),
    (0x2dd4bf, 0x0d9488),
    (0x22d3ee, 0x0891b2),
    (0x38bdf8, 0x0284c7),
    (0x60a5fa, 0x2563eb),
    (0x818cf8, 0x4f46e5),
    (0xa78bfa, 0x7c3aed),
    (0xc084fc, 0x9333ea),
    (0xe879f9, 0xc026d3),
    (0xf472b6, 0xdb2777),
    (0xfb7185, 0xe11d48),
];

/// Stable colour for a project name, so it looks the same every time.
pub fn project_color(name: &str, dark: bool) -> Hsla {
    let seed = name.trim().to_lowercase();
    let seed = if seed.is_empty() {
        "project".into()
    } else {
        seed
    };
    let index = seed
        .chars()
        .fold(0usize, |i, c| (i * 31 + c as usize) % COLORS.len());
    let (light_shade, dark_shade) = (COLORS[index].1, COLORS[index].0);
    rgb(if dark { dark_shade } else { light_shade }).into()
}

/// Icon files a project commonly ships, checked in this order.
const ICON_FILES: [&str; 24] = [
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "icon.svg",
    "icon.png",
    "logo.svg",
    "logo.png",
    "public/favicon.svg",
    "public/favicon.png",
    "public/favicon.ico",
    "public/icon.svg",
    "public/icon.png",
    "public/logo.svg",
    "public/logo.png",
    "static/favicon.svg",
    "static/favicon.png",
    "static/favicon.ico",
    "app/icon.svg",
    "app/icon.png",
    "app/favicon.ico",
    "src/app/icon.svg",
    "src/app/icon.png",
    "src/app/favicon.ico",
    "assets/logo.png",
];

/// The project's own icon, if it has a small one in a usual place.
pub fn find_project_icon(project: &Path) -> Option<PathBuf> {
    ICON_FILES.iter().map(|f| project.join(f)).find(|path| {
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() < 1 << 20)
    })
}

/// Square tile with the project's initials on a tint of its colour.
pub fn monogram_tile(name: &str, size: f32, mono: SharedString, dark: bool) -> Div {
    let color = project_color(name, dark);
    let text = monogram(name);
    let font = if text.chars().count() > 1 {
        size * 0.5
    } else {
        size * 0.62
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size * 0.25))
        .bg(color.opacity(if dark { 0.2 } else { 0.14 }))
        .text_color(color)
        .font_family(mono)
        .text_size(px(font))
        .line_height(px(size))
        .font_weight(FontWeight::BOLD)
        .child(text)
}

/// The project's icon file, or its monogram when it has none (or it fails to load).
pub fn project_mark(
    name: &str,
    icon: Option<PathBuf>,
    size: f32,
    mono: SharedString,
    dark: bool,
) -> AnyElement {
    match icon {
        Some(path) => {
            let name = name.to_owned();
            img(path)
                .flex_shrink_0()
                .size(px(size))
                .rounded(px(size * 0.25))
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || {
                    monogram_tile(&name, size, mono.clone(), dark).into_any_element()
                })
                .into_any_element()
        }
        None => monogram_tile(name, size, mono, dark).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{monogram, project_color, vendor_key};

    #[test]
    fn monograms() {
        assert_eq!(monogram("better-code-rust"), "BC");
        assert_eq!(monogram("website"), "W");
        assert_eq!(monogram("myApp"), "MA");
        assert_eq!(monogram("zażółć gęślą"), "ZG");
        assert_eq!(monogram("__"), "?");
    }

    #[test]
    fn model_vendors() {
        let key = |m| vendor_key(m).map(|v| v.1);
        assert_eq!(
            key("kilo/deepseek/deepseek-v4"),
            Some("logos/models/deepseek.svg")
        );
        assert_eq!(key("kilo/~openai/gpt-6"), Some("logos/models/openai.svg"));
        assert_eq!(key("kilo/x-ai/grok-5"), Some("logos/models/xai.svg"));
        assert_eq!(key("kilo/kilo-auto/free"), Some("logos/kilo.svg"));
        assert_eq!(key("gpt-6-astra"), Some("logos/models/openai.svg"));
        assert_eq!(key("claude-opus-5"), Some("logos/claude.svg"));
        assert_eq!(key("kilo/aion-labs/aion-3.5"), None);
    }

    #[test]
    fn colours_are_stable() {
        assert_eq!(
            project_color("better-code-rust", true),
            project_color("Better-Code-Rust ", true)
        );
    }
}
