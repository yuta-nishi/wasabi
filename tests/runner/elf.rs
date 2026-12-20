extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use wasabi::app::elf;

const PHDR_LENGTH: usize = 56;
const PHDR_TABLE: usize = 64;

struct Program {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    file_size: u64,
    memory_size: u64,
}

fn put(image: &mut [u8], offset: usize, bytes: &[u8]) {
    image[offset..offset + bytes.len()].copy_from_slice(bytes);
}

fn put_program_header(image: &mut [u8], index: usize, program: &Program) {
    let at = PHDR_TABLE + index * PHDR_LENGTH;
    put(image, at, &program.kind.to_le_bytes());
    put(image, at + 4, &program.flags.to_le_bytes());
    put(image, at + 8, &program.offset.to_le_bytes());
    put(image, at + 16, &program.vaddr.to_le_bytes());
    put(image, at + 24, &program.vaddr.to_le_bytes());
    put(image, at + 32, &program.file_size.to_le_bytes());
    put(image, at + 40, &program.memory_size.to_le_bytes());
    put(image, at + 48, &0x1000u64.to_le_bytes());
}

/// An ELF64 little-endian x86_64 image with `programs` in its table and 0x200
/// bytes of body behind it.
fn image(kind: u16, entry: u64, programs: &[Program]) -> Vec<u8> {
    let mut image = vec![0u8; PHDR_TABLE + programs.len() * PHDR_LENGTH + 0x200];
    put(&mut image, 0, &elf::MAGIC);
    image[4] = 2; // ELFCLASS64
    image[5] = 1; // ELFDATA2LSB
    image[6] = 1; // EV_CURRENT
    put(&mut image, 16, &kind.to_le_bytes());
    put(&mut image, 18, &62u16.to_le_bytes()); // EM_X86_64
    put(&mut image, 20, &1u32.to_le_bytes());
    put(&mut image, 24, &entry.to_le_bytes());
    put(&mut image, 32, &(PHDR_TABLE as u64).to_le_bytes());
    put(&mut image, 54, &(PHDR_LENGTH as u16).to_le_bytes());
    put(&mut image, 56, &(programs.len() as u16).to_le_bytes());
    for (index, program) in programs.iter().enumerate() {
        put_program_header(&mut image, index, program);
    }
    image
}

pub fn an_elf_header_names_where_to_start() {
    let bytes = image(2, 0x401000, &[]);
    let header = elf::header(&bytes).expect("an ELF header");
    assert_eq!(header.entry, 0x401000);
    assert_eq!(header.program_headers, PHDR_TABLE as u64);
    assert_eq!(usize::from(header.program_header_size), PHDR_LENGTH);
    assert_eq!(header.program_header_count, 0);
}

pub fn the_program_headers_become_segments() {
    let programs = [
        Program {
            kind: elf::LOAD,
            flags: 5,
            offset: 0,
            vaddr: 0x400000,
            file_size: 0x100,
            memory_size: 0x200,
        },
        Program {
            kind: elf::LOAD,
            flags: 6,
            offset: 0x100,
            vaddr: 0x401000,
            file_size: 0x20,
            memory_size: 0x100,
        },
        Program {
            kind: elf::TLS,
            flags: 4,
            offset: 0x100,
            vaddr: 0x401000,
            file_size: 0x10,
            memory_size: 0x10,
        },
    ];
    let bytes = image(3, 0x400180, &programs);
    let header = elf::header(&bytes).expect("an ELF header");
    let read = elf::segments(&bytes, header);
    assert_eq!(read.len(), programs.len());
    for (segment, program) in read.iter().zip(&programs) {
        assert_eq!(segment.kind, program.kind);
        assert_eq!(segment.flags, program.flags);
        assert_eq!(segment.offset, program.offset);
        assert_eq!(segment.vaddr, program.vaddr);
        assert_eq!(segment.file_size, program.file_size);
        assert_eq!(segment.memory_size, program.memory_size);
    }

    let loads: Vec<_> = read
        .iter()
        .filter(|segment| segment.kind == elf::LOAD)
        .collect();
    assert_eq!(loads.len(), 2);
    assert!(loads.iter().any(|segment| {
        segment.flags & elf::EXECUTE != 0
            && (segment.vaddr..segment.vaddr + segment.memory_size)
                .contains(&header.entry)
    }));
    assert!(read.iter().any(|segment| segment.kind == elf::TLS));
}

pub fn something_that_is_not_an_elf_is_refused() {
    assert!(elf::header(b"\x7fEL").is_none());
    assert!(elf::header(&[0; 64]).is_none());

    let mut thirty_two_bit = image(2, 0x401000, &[]);
    thirty_two_bit[4] = 1; // ELFCLASS32
    assert!(elf::header(&thirty_two_bit).is_none());

    let mut other_machine = image(2, 0x401000, &[]);
    put(&mut other_machine, 18, &0xb7u16.to_le_bytes()); // EM_AARCH64
    assert!(elf::header(&other_machine).is_none());
}
