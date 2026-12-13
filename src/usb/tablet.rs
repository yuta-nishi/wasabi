//! The tablet's report, as its report descriptor describes it.
//!
//! Unlike a boot keyboard, a tablet has no fixed report: the descriptor says
//! where its buttons and pointer live, and how many bits each takes.

use crate::usb::report::Field;
use crate::usb::report::fields;
use core::fmt;

/// The usage pages and usages the tablet's fields are found by (HID Usage
/// Tables 1.12, sections 4 and 6).
const GENERIC_DESKTOP: u16 = 0x01;
const X: u16 = 0x30;
const Y: u16 = 0x31;
const BUTTON: u16 = 0x09;

/// Where the tablet's buttons and pointer sit in its reports.
pub struct Tablet {
    /// The button bits as one run, the first button at bit 0.
    buttons: Field,
    x: Field,
    y: Field,
}

/// The buttons a report holds (HID Usage Tables 1.12, 6.3: button 1 is the
/// left button, 2 the right and 3 the middle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons(pub u32);

impl Buttons {
    pub const LEFT: Self = Self(1 << 0);
    pub const RIGHT: Self = Self(1 << 1);
    pub const MIDDLE: Self = Self(1 << 2);
}

impl fmt::Display for Buttons {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (button, name) in [
            (Self::LEFT, "left"),
            (Self::RIGHT, "right"),
            (Self::MIDDLE, "middle"),
        ] {
            if self.0 & button.0 != 0 {
                if !first {
                    f.write_str("+")?;
                }
                f.write_str(name)?;
                first = false;
            }
        }
        if first {
            f.write_str("-")?;
        }
        Ok(())
    }
}

/// One report: which buttons are held, and where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub buttons: Buttons,
    pub x: u16,
    pub y: u16,
}

impl Tablet {
    /// Reads the button, X and Y fields out of a report descriptor; `None` when
    /// it describes something else.
    pub fn new(descriptor: &[u8]) -> Option<Self> {
        let fields = fields(descriptor);
        let buttons = button_run(&fields)?;
        let x = *fields
            .iter()
            .find(|field| field.usage_page == GENERIC_DESKTOP && field.usage == X)?;
        let y = *fields
            .iter()
            .find(|field| field.usage_page == GENERIC_DESKTOP && field.usage == Y)?;
        Some(Self { buttons, x, y })
    }

    pub fn decode(&self, report: &[u8]) -> Option<State> {
        Some(State {
            buttons: Buttons(self.buttons.value(report)?),
            x: u16::try_from(self.x.value(report)?).ok()?,
            y: u16::try_from(self.y.value(report)?).ok()?,
        })
    }
}

/// The run of button bits, from the first button to the last.
fn button_run(fields: &[Field]) -> Option<Field> {
    let buttons = fields.iter().filter(|field| field.usage_page == BUTTON);
    let first = buttons.clone().min_by_key(|field| field.offset)?;
    let last = buttons.max_by_key(|field| field.offset + field.size)?;
    Some(Field {
        usage_page: BUTTON,
        usage: first.usage,
        offset: first.offset,
        size: last.offset + last.size - first.offset,
    })
}
