//! Keyboard emulation: turn pads and buttons into key presses.
//!
//! Linux uses a uinput virtual keyboard, which works on X11 and every
//! Wayland compositor. Windows and macOS use `enigo`.

use anyhow::{Result, anyhow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl,
    Shift,
    Alt,
    Super,
    Space,
    Enter,
    Tab,
    Esc,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    Next,
    Prev,
}

/// Parse a combo like `ctrl+shift+a`, `space`, `f5`, `volumeup`.
pub fn parse_combo(s: &str) -> Result<Vec<Key>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for part in s.split('+').map(str::trim) {
        let lower = part.to_ascii_lowercase();
        let key = match lower.as_str() {
            "ctrl" | "control" => Key::Ctrl,
            "shift" => Key::Shift,
            "alt" | "option" => Key::Alt,
            "super" | "meta" | "win" | "cmd" | "command" => Key::Super,
            "space" => Key::Space,
            "enter" | "return" => Key::Enter,
            "tab" => Key::Tab,
            "esc" | "escape" => Key::Esc,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" | "pgup" => Key::PageUp,
            "pagedown" | "pgdn" => Key::PageDown,
            "volumeup" | "volup" => Key::VolumeUp,
            "volumedown" | "voldown" => Key::VolumeDown,
            "mute" => Key::Mute,
            "playpause" | "play" => Key::PlayPause,
            "next" => Key::Next,
            "prev" | "previous" => Key::Prev,
            "plus" => Key::Char('='), // '+' itself is the separator
            f if f.len() >= 2
                && f.starts_with('f')
                && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) =>
            {
                Key::F(f[1..].parse().unwrap())
            }
            c if c.chars().count() == 1 => {
                let ch = c.chars().next().unwrap();
                if !(ch.is_ascii_alphanumeric() || "-=[];',./`\\".contains(ch)) {
                    return Err(anyhow!("unsupported key '{part}'"));
                }
                Key::Char(ch)
            }
            _ => return Err(anyhow!("unknown key '{part}'")),
        };
        keys.push(key);
    }
    Ok(keys)
}

pub fn combo_label(keys: &[Key]) -> String {
    keys.iter()
        .map(|k| match k {
            Key::Char(c) => c.to_ascii_uppercase().to_string(),
            Key::F(n) => format!("F{n}"),
            other => format!("{other:?}").to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub struct KeySender {
    imp: imp::Backend,
}

impl KeySender {
    pub fn new() -> Result<Self> {
        Ok(Self {
            imp: imp::Backend::new()?,
        })
    }

    /// Press all keys of the combo in order.
    pub fn press(&mut self, combo: &[Key]) {
        for k in combo {
            self.imp.key(*k, true);
        }
        self.imp.sync();
    }

    /// Release the combo in reverse order.
    pub fn release(&mut self, combo: &[Key]) {
        for k in combo.iter().rev() {
            self.imp.key(*k, false);
        }
        self.imp.sync();
    }

    pub fn tap(&mut self, combo: &[Key]) {
        self.press(combo);
        self.release(combo);
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Key;
    use anyhow::Result;
    use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};

    pub struct Backend {
        dev: VirtualDevice,
        pending: Vec<InputEvent>,
    }

    fn code(k: Key) -> Option<KeyCode> {
        Some(match k {
            Key::Ctrl => KeyCode::KEY_LEFTCTRL,
            Key::Shift => KeyCode::KEY_LEFTSHIFT,
            Key::Alt => KeyCode::KEY_LEFTALT,
            Key::Super => KeyCode::KEY_LEFTMETA,
            Key::Space => KeyCode::KEY_SPACE,
            Key::Enter => KeyCode::KEY_ENTER,
            Key::Tab => KeyCode::KEY_TAB,
            Key::Esc => KeyCode::KEY_ESC,
            Key::Backspace => KeyCode::KEY_BACKSPACE,
            Key::Delete => KeyCode::KEY_DELETE,
            Key::Up => KeyCode::KEY_UP,
            Key::Down => KeyCode::KEY_DOWN,
            Key::Left => KeyCode::KEY_LEFT,
            Key::Right => KeyCode::KEY_RIGHT,
            Key::Home => KeyCode::KEY_HOME,
            Key::End => KeyCode::KEY_END,
            Key::PageUp => KeyCode::KEY_PAGEUP,
            Key::PageDown => KeyCode::KEY_PAGEDOWN,
            Key::VolumeUp => KeyCode::KEY_VOLUMEUP,
            Key::VolumeDown => KeyCode::KEY_VOLUMEDOWN,
            Key::Mute => KeyCode::KEY_MUTE,
            Key::PlayPause => KeyCode::KEY_PLAYPAUSE,
            Key::Next => KeyCode::KEY_NEXTSONG,
            Key::Prev => KeyCode::KEY_PREVIOUSSONG,
            Key::F(n) => KeyCode::new(KeyCode::KEY_F1.code() + (n as u16 - 1)),
            Key::Char(c) => match c.to_ascii_lowercase() {
                'a' => KeyCode::KEY_A,
                'b' => KeyCode::KEY_B,
                'c' => KeyCode::KEY_C,
                'd' => KeyCode::KEY_D,
                'e' => KeyCode::KEY_E,
                'f' => KeyCode::KEY_F,
                'g' => KeyCode::KEY_G,
                'h' => KeyCode::KEY_H,
                'i' => KeyCode::KEY_I,
                'j' => KeyCode::KEY_J,
                'k' => KeyCode::KEY_K,
                'l' => KeyCode::KEY_L,
                'm' => KeyCode::KEY_M,
                'n' => KeyCode::KEY_N,
                'o' => KeyCode::KEY_O,
                'p' => KeyCode::KEY_P,
                'q' => KeyCode::KEY_Q,
                'r' => KeyCode::KEY_R,
                's' => KeyCode::KEY_S,
                't' => KeyCode::KEY_T,
                'u' => KeyCode::KEY_U,
                'v' => KeyCode::KEY_V,
                'w' => KeyCode::KEY_W,
                'x' => KeyCode::KEY_X,
                'y' => KeyCode::KEY_Y,
                'z' => KeyCode::KEY_Z,
                '1' => KeyCode::KEY_1,
                '2' => KeyCode::KEY_2,
                '3' => KeyCode::KEY_3,
                '4' => KeyCode::KEY_4,
                '5' => KeyCode::KEY_5,
                '6' => KeyCode::KEY_6,
                '7' => KeyCode::KEY_7,
                '8' => KeyCode::KEY_8,
                '9' => KeyCode::KEY_9,
                '0' => KeyCode::KEY_0,
                '-' => KeyCode::KEY_MINUS,
                '=' => KeyCode::KEY_EQUAL,
                '[' => KeyCode::KEY_LEFTBRACE,
                ']' => KeyCode::KEY_RIGHTBRACE,
                ';' => KeyCode::KEY_SEMICOLON,
                '\'' => KeyCode::KEY_APOSTROPHE,
                ',' => KeyCode::KEY_COMMA,
                '.' => KeyCode::KEY_DOT,
                '/' => KeyCode::KEY_SLASH,
                '`' => KeyCode::KEY_GRAVE,
                '\\' => KeyCode::KEY_BACKSLASH,
                _ => return None,
            },
        })
    }

    impl Backend {
        pub fn new() -> Result<Self> {
            let mut keys = AttributeSet::<KeyCode>::new();
            // register the whole standard keyboard range so any key can be sent
            for c in 1..=248u16 {
                keys.insert(KeyCode::new(c));
            }
            let dev = VirtualDevice::builder()
                .map_err(|e| anyhow::anyhow!("/dev/uinput: {e} (see README: udev rule)"))?
                .name("Padisah Virtual Keyboard")
                .with_keys(&keys)?
                .build()?;
            Ok(Self {
                dev,
                pending: Vec::new(),
            })
        }

        pub fn key(&mut self, k: Key, down: bool) {
            if let Some(c) = code(k) {
                self.pending
                    .push(InputEvent::new(EventType::KEY.0, c.code(), down as i32));
            }
        }

        pub fn sync(&mut self) {
            if !self.pending.is_empty() {
                // emit() appends a SYN_REPORT
                let _ = self.dev.emit(&self.pending);
                self.pending.clear();
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::Key;
    use anyhow::Result;
    use enigo::{Direction, Enigo, Keyboard, Settings};

    pub struct Backend {
        enigo: Enigo,
    }

    fn map(k: Key) -> enigo::Key {
        use enigo::Key as E;
        match k {
            Key::Char(c) => E::Unicode(c.to_ascii_lowercase()),
            Key::Ctrl => E::Control,
            Key::Shift => E::Shift,
            Key::Alt => E::Alt,
            Key::Super => E::Meta,
            Key::Space => E::Space,
            Key::Enter => E::Return,
            Key::Tab => E::Tab,
            Key::Esc => E::Escape,
            Key::Backspace => E::Backspace,
            Key::Delete => E::Delete,
            Key::Up => E::UpArrow,
            Key::Down => E::DownArrow,
            Key::Left => E::LeftArrow,
            Key::Right => E::RightArrow,
            Key::Home => E::Home,
            Key::End => E::End,
            Key::PageUp => E::PageUp,
            Key::PageDown => E::PageDown,
            Key::VolumeUp => E::VolumeUp,
            Key::VolumeDown => E::VolumeDown,
            Key::Mute => E::VolumeMute,
            Key::PlayPause => E::MediaPlayPause,
            Key::Next => E::MediaNextTrack,
            Key::Prev => E::MediaPrevTrack,
            Key::F(n) => match n {
                1 => E::F1,
                2 => E::F2,
                3 => E::F3,
                4 => E::F4,
                5 => E::F5,
                6 => E::F6,
                7 => E::F7,
                8 => E::F8,
                9 => E::F9,
                10 => E::F10,
                11 => E::F11,
                _ => E::F12,
            },
        }
    }

    impl Backend {
        pub fn new() -> Result<Self> {
            Ok(Self {
                enigo: Enigo::new(&Settings::default()).map_err(|e| anyhow::anyhow!("{e:?}"))?,
            })
        }

        pub fn key(&mut self, k: Key, down: bool) {
            let _ = self.enigo.key(
                map(k),
                if down {
                    Direction::Press
                } else {
                    Direction::Release
                },
            );
        }

        pub fn sync(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos() {
        assert_eq!(
            parse_combo("ctrl+shift+a").unwrap(),
            vec![Key::Ctrl, Key::Shift, Key::Char('a')]
        );
        assert_eq!(parse_combo("F5").unwrap(), vec![Key::F(5)]);
        assert_eq!(parse_combo("volumeup").unwrap(), vec![Key::VolumeUp]);
        assert!(parse_combo("ctrl+nonsense").is_err());
        assert!(parse_combo("").unwrap().is_empty());
        assert_eq!(combo_label(&parse_combo("ctrl+c").unwrap()), "CTRL+C");
    }
}
