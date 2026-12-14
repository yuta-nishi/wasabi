//! Runs a Linux ELF on the bare CPU: puts its segments where the header says,
//! builds the stack Linux hands to `_start`, and jumps.
//!
//! The binary is a static PIE, so it relocates itself from wherever it lands;
//! the OS only has to give it memory and a stack. Both come from the heap,
//! which is identity-mapped, so the addresses the app sees are the ones the
//! memory really has.

use crate::allocator::ALLOCATOR;
use crate::elf;
use alloc::alloc::Layout;
use core::arch::global_asm;
use core::ptr;

const PAGE_SIZE: usize = 4096;
const STACK_SIZE: usize = 64 * 1024;

/// The entries of the auxiliary vector Linux starts programs with
/// (x86_64 ABI, figure 3.32).
const AT_NULL: u64 = 0;
const AT_PHDR: u64 = 3;
const AT_PHENT: u64 = 4;
const AT_PHNUM: u64 = 5;
const AT_PAGESZ: u64 = 6;
const AT_ENTRY: u64 = 9;
const AT_UID: u64 = 11;
const AT_EUID: u64 = 12;
const AT_GID: u64 = 13;
const AT_EGID: u64 = 14;
const AT_HWCAP: u64 = 16;
const AT_CLKTCK: u64 = 17;
const AT_SECURE: u64 = 23;
const AT_RANDOM: u64 = 25;
const AT_EXECFN: u64 = 31;

global_asm!(
    ".global app_enter",
    "app_enter:",
    "push rax",
    "push rdx",
    "mov dx, 0x3f8",
    "mov al, 0x45",
    "out dx, al",
    "pop rdx",
    "pop rax",
    "cli",
    "mov rsp, rsi",
    "xor rbp, rbp",
    "xor rdx, rdx",
    "push rax",
    "push rdx",
    "mov dx, 0x3f8",
    "mov al, 0x4a",
    "out dx, al",
    "pop rdx",
    "pop rax",
    "mov qword ptr [rip + APP_TARGET], rdi",
    "mov qword ptr [rip + APP_STACK], rsi",
    "jmp rdi",
);

#[unsafe(no_mangle)]
pub static mut APP_TARGET: u64 = 0;
#[unsafe(no_mangle)]
pub static mut APP_STACK: u64 = 0;

unsafe extern "sysv64" {
    /// Leaves the OS behind and starts the app at `entry` with `stack` as its
    /// first RSP. It never returns.
    fn app_enter(entry: u64, stack: u64) -> !;
}

/// Loads `image` and jumps to it.
pub fn run(image: &[u8]) -> ! {
    let header = elf::header(image).expect("the app is not an ELF64 for x86_64");
    let segments = elf::segments(image, header);
    let loads: alloc::vec::Vec<_> = segments
        .iter()
        .filter(|segment| segment.kind == elf::LOAD)
        .collect();
    assert!(!loads.is_empty(), "the app has no segment to load");

    let start = loads.iter().map(|segment| segment.vaddr).min().unwrap();
    let end = loads
        .iter()
        .map(|segment| segment.vaddr + segment.memory_size)
        .max()
        .unwrap();
    let size = (end - start) as usize;
    let layout = Layout::from_size_align(size, PAGE_SIZE).expect("the app's layout");
    let memory = ALLOCATOR.alloc_with_options(layout);
    assert!(!memory.is_null(), "no memory for the app");
    let base = memory as u64 - start;

    for segment in &loads {
        // SAFETY: the segment's file range is inside the image, and the block
        // we allocated covers every load segment at `base + vaddr`.
        unsafe {
            let source = image.as_ptr().add(segment.offset as usize);
            let target = (base + segment.vaddr) as *mut u8;
            ptr::copy_nonoverlapping(source, target, segment.file_size as usize);
            ptr::write_bytes(
                target.add(segment.file_size as usize),
                0,
                (segment.memory_size - segment.file_size) as usize,
            );
        }
    }

    let stack_layout =
        Layout::from_size_align(STACK_SIZE, 16).expect("the stack's layout");
    let stack = ALLOCATOR.alloc_with_options(stack_layout);
    assert!(!stack.is_null(), "no memory for the app's stack");
    let stack_pointer = build_stack(stack, header, base);

    // SAFETY: the entry is inside the block we just filled.
    let first =
        unsafe { core::slice::from_raw_parts((base + header.entry) as *const u8, 16) };
    crate::info!("app entry bytes: {first:02x?}");
    unsafe { (memory as *mut u8).write(0x5a) };
    // SAFETY: the block is ours.
    crate::info!("app memory reads {:#x}", unsafe {
        (memory as *const u8).read()
    });
    crate::info!(
        "app: {} bytes at {:#x}, entry {:#x}, stack {:#x}",
        size,
        base,
        base + header.entry,
        stack_pointer
    );
    // SAFETY: the entry is inside the block we filled.
    let again =
        unsafe { core::slice::from_raw_parts((base + header.entry) as *const u8, 16) };
    crate::info!("app entry bytes now: {again:02x?}");
    // SAFETY: inside the block we filled.
    let probe = unsafe { core::slice::from_raw_parts((base + 0x59de0) as *const u8, 16) };
    crate::info!("bytes at 0x59de0: {probe:02x?}");
    // SAFETY: the segments are in place, the stack holds the layout Linux
    // promises `_start`, and nothing of ours runs after this.
    unsafe { app_enter(base + header.entry, stack_pointer) }
}

/// Writes `argc`, `argv`, `envp` and the auxiliary vector onto the stack and
/// returns the RSP `_start` expects.
fn build_stack(stack: *mut u8, header: elf::Header, base: u64) -> u64 {
    let mut cursor = stack as u64 + STACK_SIZE as u64;

    // The strings the pointers below refer to sit at the top.
    let path = b"saba\0";
    cursor -= path.len() as u64;
    // SAFETY: the stack was just allocated and `cursor` stays inside it.
    unsafe { ptr::copy_nonoverlapping(path.as_ptr(), cursor as *mut u8, path.len()) };
    let path_pointer = cursor;

    cursor = (cursor - 16) & !0xf;
    let random_pointer = cursor;
    for index in 0..16u64 {
        // SAFETY: as above; the block is 16 bytes wide.
        unsafe {
            (cursor as *mut u8)
                .add(index as usize)
                .write(index as u8 ^ 0x5a)
        };
    }

    // The words below, in the order `_start` walks them: argc, then the
    // pointers, then the auxiliary vector, which ends with AT_NULL.
    let mut words = alloc::vec::Vec::new();
    words.extend([1, path_pointer, 0, 0]);
    let pairs = [
        (AT_PHDR, base + header.program_headers),
        (AT_PHENT, u64::from(header.program_header_size)),
        (AT_PHNUM, u64::from(header.program_header_count)),
        (AT_PAGESZ, PAGE_SIZE as u64),
        (AT_ENTRY, base + header.entry),
        (AT_RANDOM, random_pointer),
        (AT_EXECFN, path_pointer),
        (AT_HWCAP, 0),
        (AT_CLKTCK, 100),
        (AT_SECURE, 0),
        (AT_UID, 0),
        (AT_EUID, 0),
        (AT_GID, 0),
        (AT_EGID, 0),
        (AT_NULL, 0),
    ];
    for (key, value) in pairs {
        words.extend([key, value]);
    }
    // The ABI wants RSP aligned to 16 bytes at `_start`.
    if words.len() % 2 != 0 {
        words.push(0);
    }
    let bytes = words.len() * 8;
    cursor -= bytes as u64;
    // SAFETY: the stack is large enough for the words we built.
    unsafe {
        ptr::copy_nonoverlapping(words.as_ptr() as *const u8, cursor as *mut u8, bytes);
    }
    cursor
}
