//! Which keys of a USB keyboard write what was typed here. The device reads
//! keys, not text, and gives them its own layout. Its layouts count from the
//! American one, so a key is found by what it writes there.
use gpui_kit::{Keystroke, Modifiers};

const CONTROL: u16 = 0xE0;
const SHIFT: u16 = 0xE1;
const ALT: u16 = 0xE2;
const COMMAND: u16 = 0xE3;

/// From usage 0x2D on, without and with Shift; 0x32 is not on this layout.
const SIGNS: [(&str, &str); 12] = [
    ("-", "_"),
    ("=", "+"),
    ("[", "{"),
    ("]", "}"),
    ("\\", "|"),
    ("", ""),
    (";", ":"),
    ("'", "\""),
    ("`", "~"),
    (",", "<"),
    (".", ">"),
    ("/", "?"),
];

/// The keys to press, in order; they are released the other way round.
pub(super) fn usages(key: &Keystroke) -> Vec<u16> {
    let Some((usage, shifted)) = usage(&key.key) else {
        return vec![];
    };
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = key.modifiers;
    [
        (control, CONTROL),
        (alt, ALT),
        (shift || shifted, SHIFT),
        (platform, COMMAND),
        (true, usage),
    ]
    .into_iter()
    .filter_map(|(held, usage)| held.then_some(usage))
    .collect()
}

/// The key and whether it writes this only with Shift.
fn usage(name: &str) -> Option<(u16, bool)> {
    let plain = |usage| Some((usage, false));
    match name {
        "enter" => return plain(0x28),
        "escape" => return plain(0x29),
        "backspace" => return plain(0x2A),
        "tab" => return plain(0x2B),
        "space" => return plain(0x2C),
        "insert" => return plain(0x49),
        "home" => return plain(0x4A),
        "pageup" => return plain(0x4B),
        "delete" => return plain(0x4C),
        "end" => return plain(0x4D),
        "pagedown" => return plain(0x4E),
        "right" => return plain(0x4F),
        "left" => return plain(0x50),
        "down" => return plain(0x51),
        "up" => return plain(0x52),
        _ => {}
    }
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=12).contains(&number).then(|| (0x39 + number, false));
    }
    let mut letters = name.chars();
    let (Some(one), None) = (letters.next(), letters.next()) else {
        return None;
    };
    if one.is_ascii_alphabetic() {
        let place = one.to_ascii_lowercase() as u16 - 'a' as u16;
        return Some((0x04 + place, one.is_ascii_uppercase()));
    }
    // The row of digits begins with 1 and ends with 0.
    for (row, shifted) in [("1234567890", false), ("!@#$%^&*()", true)] {
        if let Some(place) = row.find(one) {
            return Some((0x1E + place as u16, shifted));
        }
    }
    SIGNS.iter().zip(0x2D..).find_map(|((low, high), usage)| {
        (*low == name || *high == name).then_some((usage, *high == name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_keys_of_the_american_layout() {
        let keys = |text: &'static str| usages(&Keystroke::parse(text).unwrap());
        assert_eq!(keys("a"), [0x04]);
        assert_eq!(keys("shift-z"), [SHIFT, 0x1D]);
        assert_eq!(keys("1"), [0x1E]);
        assert_eq!(keys("0"), [0x27]);
        assert_eq!(keys("cmd-shift-v"), [SHIFT, COMMAND, 0x19]);
        assert_eq!(keys("alt-l"), [ALT, 0x0F]);
        assert_eq!(keys("tab"), [0x2B]);
        assert_eq!(keys("up"), [0x52]);
        assert_eq!(keys("f12"), [0x45]);
        assert!(keys("f13").is_empty());
        // macOS gives the sign and drops Shift.
        let sign = |name: &str| {
            usages(&Keystroke {
                key: name.into(),
                ..Keystroke::default()
            })
        };
        assert_eq!(sign("!"), [SHIFT, 0x1E]);
        assert_eq!(sign("-"), [0x2D]);
        assert_eq!(sign(":"), [SHIFT, 0x33]);
        assert_eq!(sign("?"), [SHIFT, 0x38]);
        assert!(sign("ö").is_empty());
    }
}
