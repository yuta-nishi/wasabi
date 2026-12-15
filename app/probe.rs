//! A tiny Linux program: it proves the loader and the `syscall` path work
//! before anything as large as `std` is involved.

#![no_std]
#![no_main]

use core::arch::global_asm;

global_asm!(
    ".global _start",
    "_start:",
    "mov rax, 1",
    "mov rdi, 1",
    "lea rsi, [rip + message]",
    "mov rdx, 6",
    "syscall",
    "mov rax, 231",
    "xor rdi, rdi",
    "syscall",
    "hlt",
    ".section .rodata",
    "message: .ascii \"probe\\n\"",
);

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
