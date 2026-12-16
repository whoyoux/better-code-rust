//! What a key sends to the programs in a terminal, as xterm does. Text is not
//! here: the system puts letters together and gives them to the input handler.
use bc_engine::terminal::Modes;
use gpui_kit::Keystroke;

pub(super) fn bytes(key: &Keystroke, modes: Modes) -> Option<Vec<u8>> {
    bytes_on(key, modes, cfg!(target_os = "macos"))
}

fn bytes_on(key: &Keystroke, modes: Modes, mac: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    let name = key.key.as_str();
    if m.platform {
        // The ends of the line, as everywhere on macOS.
        return match name {
            "left" if mac => Some(vec![0x01]),
            "right" if mac => Some(vec![0x05]),
            "backspace" if mac => Some(vec![0x15]),
            _ => None,
        };
    }
    let plain = !(m.shift || m.alt || m.control);
    let modified = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let letter = |end: char| {
        if !plain {
            format!("\x1b[1;{modified}{end}")
        } else if modes.cursor_keys {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        }
    };
    let number = |n: u8| {
        if plain {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{modified}~")
        }
    };
    let function = |end: char| {
        if plain {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[1;{modified}{end}")
        }
    };
    let sequence = match name {
        "enter" if m.alt => "\x1b\r".into(),
        "enter" => "\r".into(),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "backspace" if m.control => "\x08".into(),
        "backspace" if m.alt => "\x1b\x7f".into(),
        "backspace" => "\x7f".into(),
        // Shells move by a word with these.
        "left" if mac && m.alt => "\x1bb".into(),
        "right" if mac && m.alt => "\x1bf".into(),
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        // AltGr writes a character.
        _ if m.control && m.alt && key.key_char.is_some() => return None,
        _ if m.control => {
            let code = match name {
                "space" | "@" | "2" => 0,
                "[" | "3" => 0x1b,
                "\\" | "4" => 0x1c,
                "]" | "5" => 0x1d,
                "^" | "6" => 0x1e,
                "_" | "-" | "/" | "7" => 0x1f,
                "8" => 0x7f,
                _ => match name.as_bytes() {
                    [c] if c.is_ascii_alphabetic() => c.to_ascii_lowercase() & 0x1f,
                    _ => return None,
                },
            };
            return Some(if m.alt { vec![0x1b, code] } else { vec![code] });
        }
        // Option writes characters on macOS.
        _ if m.alt && !mac => {
            let mut text = match name {
                "space" => " ".to_owned(),
                name if name.chars().count() == 1 => name.to_owned(),
                _ => return None,
            };
            if m.shift {
                text = text.to_uppercase();
            }
            format!("\x1b{text}")
        }
        _ => return None,
    };
    Some(sequence.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::{Keystroke, Modes, bytes_on};

    #[test]
    fn keys_send_what_xterm_sends() {
        let sent = |key: &'static str, mac: bool| {
            let key = Keystroke::parse(key).unwrap();
            bytes_on(&key, Modes::default(), mac).map(|b| String::from_utf8(b).unwrap())
        };
        let expected = [
            ("ctrl-c", "\x03"),
            ("ctrl-space", "\0"),
            ("ctrl-[", "\x1b"),
            ("enter", "\r"),
            ("shift-tab", "\x1b[Z"),
            ("backspace", "\x7f"),
            ("up", "\x1b[A"),
            ("ctrl-left", "\x1b[1;5D"),
            ("shift-f5", "\x1b[15;2~"),
            ("f1", "\x1bOP"),
            ("delete", "\x1b[3~"),
        ];
        for (key, text) in expected {
            assert_eq!(sent(key, true).as_deref(), Some(text), "{key}");
        }
        assert_eq!(sent("alt-left", true).as_deref(), Some("\x1bb"));
        assert_eq!(sent("alt-b", false).as_deref(), Some("\x1bb"));
        assert_eq!(sent("alt-b", true), None);
        assert_eq!(sent("a", true), None);
        assert_eq!(sent("cmd-k", true), None);
        let modes = Modes {
            cursor_keys: true,
            ..Modes::default()
        };
        let up = Keystroke::parse("up").unwrap();
        assert_eq!(bytes_on(&up, modes, true).unwrap(), b"\x1bOA");
    }

    #[test]
    fn altgr_writes_a_character() {
        let mut key = Keystroke::parse("ctrl-alt-a").unwrap();
        key.key_char = Some("ą".into());
        assert_eq!(bytes_on(&key, Modes::default(), false), None);
    }
}
