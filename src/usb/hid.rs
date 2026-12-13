//! The boot-protocol keyboard report (USB HID 1.11, B.1).
//!
//! A report is eight bytes and describes the keyboard at one moment, not one
//! keystroke: holding a key leaves its code in every report until it is let go.
//! A caller that wants keystrokes therefore compares a report with the one
//! before it, which is what [`newly_pressed`] does.
//!
//! ```text
//! offset  length  contents
//! 0       1       modifier bits, one per key (see `modifier`)
//! 1       1       reserved
//! 2       6       usage codes of the keys held down, NO_KEY where empty
//! ```

/// Where each part of the report starts (see the map above).
const MODIFIER_BYTE: usize = 0;
const USAGE_BYTE: usize = 2;

/// How many keys one report describes at once. This is the keyboard's N-key
/// rollover under the boot protocol, not counting the modifiers.
pub const KEY_COUNT: usize = 6;

/// The length the boot protocol fixes for a keyboard report: the modifier and
/// the reserved byte, then the usage codes.
pub const REPORT_LENGTH: usize = USAGE_BYTE + KEY_COUNT;

/// The interface a boot keyboard announces (HID 1.11, 4.1 and B.1): the HID
/// class, the boot subclass and the keyboard protocol.
pub const CLASS: u8 = 3;
pub const BOOT_SUBCLASS: u8 = 1;
pub const KEYBOARD_PROTOCOL: u8 = 1;

/// What `SET_PROTOCOL` takes for the fixed report decoded here (HID 1.11,
/// 7.2.5); 1 would ask for the device's own report descriptor instead.
pub const BOOT_PROTOCOL: u16 = 0;

/// The usage code of a slot nobody is holding.
const NO_KEY: u8 = 0;

/// The bit each modifier occupies in byte 0. They are flags rather than a
/// number, since a report can hold any of them at once.
#[allow(dead_code)]
mod modifier {
    pub const LEFT_CTRL: u8 = 1 << 0;
    pub const LEFT_SHIFT: u8 = 1 << 1;
    pub const LEFT_ALT: u8 = 1 << 2;
    pub const LEFT_GUI: u8 = 1 << 3;
    pub const RIGHT_CTRL: u8 = 1 << 4;
    pub const RIGHT_SHIFT: u8 = 1 << 5;
    pub const RIGHT_ALT: u8 = 1 << 6;
    pub const RIGHT_GUI: u8 = 1 << 7;
}

/// The usage codes of the keyboard page (HID 1.11, B.1) that mean something
/// here; the rest are keys this OS has no use for yet.
mod usage {
    pub const A: u8 = 0x04;
    pub const Z: u8 = 0x1d;
    pub const ONE: u8 = 0x1e;
    pub const NINE: u8 = 0x26;
    pub const ZERO: u8 = 0x27;
    pub const ENTER: u8 = 0x28;
    pub const BACKSPACE: u8 = 0x2a;
    pub const SPACE: u8 = 0x2c;
}

/// Whether either shift key is held. The two shifts sit at bits 1 and 5 of the
/// bitmap, with ctrl at bit 0 in between, so the mask is not the lowest bits.
fn shift_held(report: &[u8]) -> bool {
    let modifiers = report.get(MODIFIER_BYTE).copied().unwrap_or(0);
    modifiers & (modifier::LEFT_SHIFT | modifier::RIGHT_SHIFT) != 0
}

/// The six usage codes the report carries, `NO_KEY` where a slot is empty.
pub fn usages(report: &[u8]) -> [u8; KEY_COUNT] {
    let mut usages = [NO_KEY; KEY_COUNT];
    if let Some(slots) = report.get(USAGE_BYTE..USAGE_BYTE + KEY_COUNT) {
        usages.copy_from_slice(slots);
    }
    usages
}

/// The characters of the usage codes that were not held in `previous`: a key the
/// keyboard keeps reporting while it is held is not typed twice.
pub fn newly_pressed(
    report: &[u8],
    previous: &[u8; KEY_COUNT],
) -> [Option<char>; KEY_COUNT] {
    let shift = shift_held(report);
    usages(report).map(|usage| {
        if previous.contains(&usage) {
            None
        } else {
            key_for(usage, shift)
        }
    })
}

/// The character one usage code means, with shift applied.
///
/// The boot protocol carries no layout, so this is the US layout the
/// specification prints in B.1; another layout would map the same codes
/// differently.
fn key_for(usage: u8, shift: bool) -> Option<char> {
    let character = match usage {
        usage::A..=usage::Z => char::from(b'a' + (usage - usage::A)),
        usage::ONE..=usage::NINE => char::from(b'1' + (usage - usage::ONE)),
        usage::ZERO => '0',
        usage::ENTER => '\n',
        usage::BACKSPACE => '\u{8}',
        usage::SPACE => ' ',
        _ => return None,
    };
    Some(if shift { shifted(character) } else { character })
}

/// The byte a character adds to the line buffer: Enter arrives as the carriage
/// return the serial port sends, and characters that are not ASCII are dropped.
pub fn byte(character: char) -> Option<u8> {
    match character {
        '\n' => Some(b'\r'),
        other if other.is_ascii() => Some(other as u8),
        _ => None,
    }
}

/// What a character becomes while shift is held, in the US layout.
fn shifted(character: char) -> char {
    match character {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        other => other.to_ascii_uppercase(),
    }
}
