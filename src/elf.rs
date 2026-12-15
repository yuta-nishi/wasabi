//! The ELF file the OS runs (System V gABI, ELF64).
//!
//! Everything the loader needs is in two tables: the header says where the
//! program header table is and where to start, and each program header says
//! what to put in memory and where.

use alloc::vec::Vec;

/// The four bytes every ELF file starts with.
pub const MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

/// The segment that holds bytes to put in memory.
pub const LOAD: u32 = 1;

/// The segment that is the template for thread-local storage.
pub const TLS: u32 = 7;

/// The per-segment flag that marks code.
pub const EXECUTE: u32 = 1 << 0;

const CLASS_64: u8 = 2;
const LITTLE_ENDIAN: u8 = 1;
/// A fixed-address executable, and a PIE the loader may place anywhere.
const EXECUTABLE: u16 = 2;
const PIE: u16 = 3;
const X86_64: u16 = 62;

/// Where to start and where the segment table is (gABI, figure 4-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub entry: u64,
    pub program_headers: u64,
    pub program_header_size: u16,
    pub program_header_count: u16,
}

/// One entry of the program header table (gABI, figure 4-25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub kind: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub file_size: u64,
    pub memory_size: u64,
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

/// The header of an ELF64 file built for x86_64 and loadable as it is; `None`
/// for anything else.
pub fn header(bytes: &[u8]) -> Option<Header> {
    if bytes.get(..4)? != MAGIC {
        return None;
    }
    if *bytes.get(4)? != CLASS_64 || *bytes.get(5)? != LITTLE_ENDIAN {
        return None;
    }
    if !matches!(u16_at(bytes, 16)?, EXECUTABLE | PIE) || u16_at(bytes, 18)? != X86_64 {
        return None;
    }
    Some(Header {
        entry: u64_at(bytes, 24)?,
        program_headers: u64_at(bytes, 32)?,
        program_header_size: u16_at(bytes, 54)?,
        program_header_count: u16_at(bytes, 56)?,
    })
}

/// The program headers of a file whose header parsed.
pub fn segments(bytes: &[u8], header: Header) -> Vec<Segment> {
    let table = header.program_headers as usize;
    let stride = usize::from(header.program_header_size);
    let mut segments = Vec::new();
    for index in 0..usize::from(header.program_header_count) {
        let start = table + index * stride;
        let Some(entry) = bytes.get(start..start + stride) else {
            break;
        };
        let Some(kind) = u32_at(entry, 0) else {
            break;
        };
        let Some(segment) = (|| {
            Some(Segment {
                kind,
                flags: u32_at(entry, 4)?,
                offset: u64_at(entry, 8)?,
                vaddr: u64_at(entry, 16)?,
                file_size: u64_at(entry, 32)?,
                memory_size: u64_at(entry, 40)?,
            })
        })() else {
            break;
        };
        segments.push(segment);
    }
    segments
}
