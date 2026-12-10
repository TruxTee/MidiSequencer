//! Keys by physical position, as Linux input key codes. Windows scan codes are the same
//! numbers for the main block, so the remote client sends them unchanged. Labels in comments
//! are the German (QWERTZ) keycaps.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Release,
    Press,
    /// Held down: the keyboard repeats it.
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: u16,
    pub kind: KeyKind,
}

impl KeyEvent {
    /// Wire format of the remote connection: code (little endian), kind.
    pub fn encode(self) -> [u8; 3] {
        let k = match self.kind {
            KeyKind::Release => 0,
            KeyKind::Press => 1,
            KeyKind::Repeat => 2,
        };
        let c = self.code.to_le_bytes();
        [c[0], c[1], k]
    }

    pub fn decode(b: [u8; 3]) -> Option<KeyEvent> {
        let kind = match b[2] {
            0 => KeyKind::Release,
            1 => KeyKind::Press,
            2 => KeyKind::Repeat,
            _ => return None,
        };
        Some(KeyEvent { code: u16::from_le_bytes([b[0], b[1]]), kind })
    }
}

pub const ESC: u16 = 1;
pub const DIGIT_1: u16 = 2; // 1..9 are 2..10, 0 is 11
pub const DIGIT_0: u16 = 11;
pub const BACKSPACE: u16 = 14;
pub const TAB: u16 = 15;
pub const ENTER: u16 = 28;
pub const CIRCUMFLEX: u16 = 41; // ^ left of 1
pub const LSHIFT: u16 = 42;
pub const RSHIFT: u16 = 54;
pub const DOT: u16 = 52; // .
pub const DASH: u16 = 53; // -
pub const O_UMLAUT: u16 = 39; // Ö
pub const A_UMLAUT: u16 = 40; // Ä
pub const SPACE: u16 = 57;
pub const F1: u16 = 59; // F1..F10 are 59..68
pub const F11: u16 = 87;
pub const F12: u16 = 88;
pub const KP_ENTER: u16 = 96;
pub const HOME: u16 = 102;
pub const UP: u16 = 103;
pub const PAGE_UP: u16 = 104;
pub const LEFT: u16 = 105;
pub const RIGHT: u16 = 106;
pub const END: u16 = 107;
pub const DOWN: u16 = 108;
pub const PAGE_DOWN: u16 = 109;
pub const INSERT: u16 = 110;
pub const DELETE: u16 = 111;

/// F-key number 1..=12, or None.
pub fn fkey(code: u16) -> Option<u8> {
    match code {
        59..=68 => Some((code - 58) as u8),
        F11 => Some(11),
        F12 => Some(12),
        _ => None,
    }
}

/// The 4 x 8 step block: 1-8, Q-I, A-K, Y-, (QWERTZ). Returns the step 0..32.
pub fn step_key(code: u16) -> Option<usize> {
    match code {
        2..=9 => Some((code - 2) as usize),
        16..=23 => Some((code - 16) as usize + 8),
        30..=37 => Some((code - 30) as usize + 16),
        44..=51 => Some((code - 44) as usize + 24),
        _ => None,
    }
}

/// What the key types on a German layout, for names and values.
pub fn qwertz_char(code: u16, shift: bool) -> Option<char> {
    const ROW1: &str = "1234567890"; // codes 2..11
    const ROW2: &str = "qwertzuiop"; // 16..25
    const ROW3: &str = "asdfghjkl"; // 30..38
    const ROW4: &str = "yxcvbnm"; // 44..50
    let pick = |s: &str, i: u16| s.chars().nth(i as usize);
    let c = match code {
        2..=11 => {
            if shift {
                return None;
            }
            pick(ROW1, code - 2)
        }
        16..=25 => pick(ROW2, code - 16),
        30..=38 => pick(ROW3, code - 30),
        44..=50 => pick(ROW4, code - 44),
        12 => Some('#'), // ß key position; # is easier to read in names
        51 => return Some(if shift { ';' } else { ',' }),
        DOT => return Some(if shift { ':' } else { '.' }),
        DASH => return Some(if shift { '_' } else { '-' }),
        SPACE => return Some(' '),
        _ => None,
    }?;
    Some(if shift { c.to_ascii_uppercase() } else { c })
}
