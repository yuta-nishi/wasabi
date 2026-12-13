//! The HID report descriptor (HID 1.11, 6.2.2) and the input fields it
//! describes.
//!
//! A device that has no boot protocol says what its reports hold only here: a
//! sequence of items, each a prefix byte and up to four data bytes. Global
//! items set the state the next main item needs (usage page, report size and
//! count), local items list the usages it covers, and an `Input` main item
//! turns that state into fields and moves the report's bit cursor along.

use alloc::vec::Vec;

/// The item prefix (HID 1.11, 6.2.2.2): data size in bits 0-1, type in bits
/// 2-3, tag in bits 4-7.
const SIZE_MASK: u8 = 0b11;
const TYPE_SHIFT: u32 = 2;
const TAG_SHIFT: u32 = 4;

/// The item types.
const MAIN: u8 = 0;
const GLOBAL: u8 = 1;
const LOCAL: u8 = 2;

/// The global tags this module reads.
const USAGE_PAGE: u8 = 0x0;
const REPORT_SIZE: u8 = 0x7;
const REPORT_COUNT: u8 = 0x9;

/// The local tags this module reads.
const USAGE: u8 = 0x0;
const USAGE_MIN: u8 = 0x1;
const USAGE_MAX: u8 = 0x2;

const INPUT: u8 = 0x8;

/// The input item's flags (HID 1.11, 6.2.2.5): constant fields carry no data,
/// and only variable ones are one usage per field.
const CONSTANT: u32 = 1 << 0;
const VARIABLE: u32 = 1 << 1;

/// One input field: a usage, and where its bits sit in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub usage_page: u16,
    pub usage: u16,
    /// The bit where the field starts, counted from the report's first byte.
    pub offset: usize,
    pub size: usize,
}

impl Field {
    /// The value the field holds in `report`, little-endian: the first bit of
    /// the field is the least significant.
    pub fn value(&self, report: &[u8]) -> Option<u32> {
        let mut value = 0;
        for bit in 0..self.size {
            let index = self.offset + bit;
            let byte = report.get(index / 8)?;
            value |= u32::from((byte >> (index % 8)) & 1) << bit;
        }
        Some(value)
    }
}

/// Walks a report descriptor and returns the input fields it describes, in the
/// order they occupy the report. Report IDs are not handled: a descriptor that
/// uses them describes several reports, and none of this OS's devices do.
pub fn fields(descriptor: &[u8]) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut globals = Globals::default();
    let mut locals = Locals::default();
    let mut offset = 0;
    let mut bytes = descriptor;
    while let Some((prefix, rest)) = bytes.split_first() {
        let size = match prefix & SIZE_MASK {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if rest.len() < size {
            break;
        }
        let (data, rest) = rest.split_at(size);
        bytes = rest;
        let value = data
            .iter()
            .rev()
            .fold(0u32, |value, byte| (value << 8) | u32::from(*byte));
        let tag = prefix >> TAG_SHIFT;
        match (prefix >> TYPE_SHIFT) & 0b11 {
            GLOBAL => globals.set(tag, value),
            LOCAL => locals.set(tag, value),
            MAIN => {
                if tag == INPUT {
                    fields.extend(globals.input_fields(&locals, value, &mut offset));
                }
                locals.clear();
            }
            _ => {}
        }
    }
    fields
}

#[derive(Default)]
struct Globals {
    usage_page: u16,
    report_size: usize,
    report_count: usize,
}

impl Globals {
    fn set(&mut self, tag: u8, value: u32) {
        match tag {
            USAGE_PAGE => self.usage_page = value as u16,
            REPORT_SIZE => self.report_size = value as usize,
            REPORT_COUNT => self.report_count = value as usize,
            _ => {}
        }
    }

    /// The fields one `Input` item describes, and the bit cursor after them.
    fn input_fields(
        &self,
        locals: &Locals,
        flags: u32,
        offset: &mut usize,
    ) -> Vec<Field> {
        let mut fields = Vec::new();
        for index in 0..self.report_count {
            if flags & CONSTANT == 0
                && flags & VARIABLE != 0
                && let Some(usage) = locals.usage_at(index)
            {
                fields.push(Field {
                    usage_page: self.usage_page,
                    usage,
                    offset: *offset,
                    size: self.report_size,
                });
            }
            *offset += self.report_size;
        }
        fields
    }
}

/// The usages an `Input` item covers, cleared by every main item.
#[derive(Default)]
struct Locals {
    usages: Vec<u16>,
    usage_min: Option<u16>,
    usage_max: Option<u16>,
}

impl Locals {
    fn set(&mut self, tag: u8, value: u32) {
        match tag {
            USAGE => self.usages.push(value as u16),
            USAGE_MIN => self.usage_min = Some(value as u16),
            USAGE_MAX => self.usage_max = Some(value as u16),
            _ => {}
        }
    }

    /// The usage of field `index`: the listed usages in order, then the range,
    /// repeating the last listed usage for the rest of the field.
    fn usage_at(&self, index: usize) -> Option<u16> {
        if let Some(usage) = self.usages.get(index) {
            return Some(*usage);
        }
        if let Some(last) = self.usages.last() {
            return Some(*last);
        }
        let usage = self.usage_min?.checked_add(index as u16)?;
        match self.usage_max {
            Some(max) if usage > max => None,
            _ => Some(usage),
        }
    }

    fn clear(&mut self) {
        self.usages.clear();
        self.usage_min = None;
        self.usage_max = None;
    }
}
