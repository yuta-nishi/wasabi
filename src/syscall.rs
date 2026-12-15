//! The Linux system-call interface the OS offers the apps it runs.
//!
//! An app enters the kernel with the `syscall` instruction. The CPU jumps to
//! the address in `IA32_LSTAR` with the kernel's code segment and leaves the
//! return address in RCX and the flags in R11; the arguments arrive in
//! RDI, RSI, RDX, R10, R8 and R9, and RAX carries the call number. The handler
//! saves those, calls the dispatcher, and returns with `iretq`: `sysret` cannot
//! return to CPL0, because it derives SS from the same field as CS.

use crate::console;
use crate::qemu::QemuExitCode;
use crate::qemu::exit_qemu;
use crate::timer;
use crate::x86::read_msr;
use crate::x86::write_msr;
use alloc::alloc::Layout;
use core::arch::global_asm;
use core::ptr;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering;

const IA32_EFER: u32 = 0xc000_0080;
const IA32_STAR: u32 = 0xc000_0081;
const IA32_LSTAR: u32 = 0xc000_0082;
const IA32_FMASK: u32 = 0xc000_0084;
const IA32_FS_BASE: u32 = 0xc000_0100;

const KERNEL_CODE: u64 = 0x08;
const INTERRUPT_FLAG: u64 = 0x200;

const READ: u64 = 0;
const WRITE: u64 = 1;
const CLOSE: u64 = 3;
const POLL: u64 = 7;
const MMAP: u64 = 9;
const MPROTECT: u64 = 10;
const MUNMAP: u64 = 11;
const BRK: u64 = 12;
const RT_SIGACTION: u64 = 13;
const RT_SIGPROCMASK: u64 = 14;
const IOCTL: u64 = 16;
const MADVISE: u64 = 28;
const NANOSLEEP: u64 = 35;
const GETPID: u64 = 39;
const SCHED_YIELD: u64 = 24;
const UNAME: u64 = 63;
const FCNTL: u64 = 72;
const GETCWD: u64 = 79;
const READLINK: u64 = 89;
const ARCH_PRCTL: u64 = 158;
const TKILL: u64 = 200;
const FUTEX: u64 = 202;
const SCHED_GETAFFINITY: u64 = 204;
const SET_TID_ADDRESS: u64 = 218;
const CLOCK_GETTIME: u64 = 228;
const EXIT_GROUP: u64 = 231;
const PRLIMIT64: u64 = 302;
const GETRANDOM: u64 = 318;
const SET_ROBUST_LIST: u64 = 273;
const SIGALTSTACK: u64 = 131;

const ARCH_SET_FS: u64 = 0x1002;

const ENOENT: u64 = 2;
const ENOTTY: u64 = 25;
const ENOSYS: u64 = 38;

const PAGE_SIZE: usize = 4096;
const STACK_SIZE: usize = 16 * 1024;

#[repr(align(16))]
struct Stack([u8; STACK_SIZE]);

static mut SYSCALL_STACK: Stack = Stack([0; STACK_SIZE]);

// Named by the assembly above, which is why they are not mangled.
#[unsafe(no_mangle)]
#[allow(dead_code)]
static mut SYSCALL_STACK_TOP: u64 = 0;
#[unsafe(no_mangle)]
#[allow(dead_code)]
static mut USER_STACK_POINTER: u64 = 0;

/// Where `brk` starts and how far it may grow.
static HEAP_START: AtomicU64 = AtomicU64::new(0);
static HEAP_END: AtomicU64 = AtomicU64::new(0);
/// A hash seed and the other random bytes `getrandom` hands out.
static RANDOM: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);

global_asm!(
    ".global syscall_entry",
    "syscall_entry:",
    // Save the app's stack first: nothing may touch it, not even the red zone.
    "mov qword ptr [rip + USER_STACK_POINTER], rsp",
    "mov rsp, qword ptr [rip + SYSCALL_STACK_TOP]",
    // The frame `iretq` needs, pushed in the order it pops them. RCX and R11
    // are free from here on: the frame holds the RIP and the flags.
    "push 0x10",
    "push qword ptr [rip + USER_STACK_POINTER]",
    "push r11",
    "push 0x08",
    "push rcx",
    // The call number and its arguments, as one block for the dispatcher.
    // They are also what the app expects to find unchanged afterwards, since
    // Linux promises to preserve every register but RAX.
    "push r9",
    "push r8",
    "push r10",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rax",
    "mov rdi, rsp",
    "call syscall_dispatch",
    "mov rcx, rax",
    "pop rax",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop r10",
    "pop r8",
    "pop r9",
    "mov rax, rcx",
    "iretq",
);

unsafe extern "C" {
    static syscall_entry: u8;
}

/// Points the CPU at the handler and lets it run the `syscall` instruction.
pub fn init() {
    // SAFETY: the stack is ours and lives as long as the OS does.
    unsafe {
        SYSCALL_STACK_TOP = ptr::addr_of!(SYSCALL_STACK.0) as u64 + STACK_SIZE as u64;
    }
    // SCE: the bit that makes `syscall` an instruction instead of an exception.
    write_msr(IA32_EFER, read_msr(IA32_EFER) | 1);
    write_msr(IA32_LSTAR, ptr::addr_of!(syscall_entry) as u64);
    // STAR[47:32] is the kernel's code segment: SYSCALL loads CS from there and
    // SS from the next slot.
    write_msr(IA32_STAR, KERNEL_CODE << 32);
    // Clear the interrupt flag on entry: the handler runs on its own stack and
    // must not be interrupted half-way through the switch.
    write_msr(IA32_FMASK, INTERRUPT_FLAG);
    crate::info!(
        "syscalls installed: entry {:#x}, stack {:#x}",
        ptr::addr_of!(syscall_entry) as u64,
        unsafe { SYSCALL_STACK_TOP }
    );
}

/// The dispatcher the handler calls: `args[0]` is the call number and
/// `args[1..7]` its arguments. The return value becomes RAX.
///
/// # Safety
///
/// `args` must point at the seven words the handler pushed.
#[unsafe(no_mangle)]
unsafe extern "sysv64" fn syscall_dispatch(args: *const u64) -> u64 {
    let number = unsafe { *args };
    let a0 = unsafe { *args.add(1) };
    let a1 = unsafe { *args.add(2) };
    let a2 = unsafe { *args.add(3) };
    let a3 = unsafe { *args.add(4) };
    let _a4 = unsafe { *args.add(5) };
    let _a5 = unsafe { *args.add(6) };
    match number {
        WRITE => write(a0, a1, a2),
        EXIT_GROUP => exit(a0),
        MMAP => mmap(a0, a1, a3),
        BRK => brk(a0),
        ARCH_PRCTL => arch_prctl(a0, a1),
        CLOCK_GETTIME => clock_gettime(a1),
        GETRANDOM => getrandom(a0, a1),
        NANOSLEEP => nanosleep(a0),
        UNAME => uname(a0),
        PRLIMIT64 => prlimit(a0, a2),
        READ => 0,
        CLOSE | MPROTECT | MUNMAP | MADVISE | SCHED_YIELD | FCNTL | GETCWD
        | RT_SIGACTION | RT_SIGPROCMASK | SET_TID_ADDRESS | SET_ROBUST_LIST
        | SIGALTSTACK | SCHED_GETAFFINITY | FUTEX | POLL | TKILL => 0,
        GETPID => 1,
        IOCTL => error(ENOTTY),
        READLINK => error(ENOENT),
        other => {
            crate::warn!("syscall {other} is not implemented");
            error(ENOSYS)
        }
    }
}

fn error(errno: u64) -> u64 {
    0u64.wrapping_sub(errno)
}

fn write(fd: u64, buffer: u64, count: u64) -> u64 {
    if fd != 1 && fd != 2 {
        return error(ENOENT);
    }
    let bytes =
        unsafe { core::slice::from_raw_parts(buffer as *const u8, count as usize) };
    match core::str::from_utf8(bytes) {
        Ok(text) => console::print_str(text),
        Err(_) => console::print_str("<not utf-8>"),
    }
    count
}

fn exit(code: u64) -> u64 {
    crate::println!("app exited with {code}");
    let status = if code == 0 {
        QemuExitCode::Success
    } else {
        QemuExitCode::Fail
    };
    exit_qemu(status)
}

/// Anonymous private mappings become a zeroed block from the OS heap, which is
/// identity-mapped, so the address the app gets is the one it can use.
fn mmap(address: u64, length: u64, flags: u64) -> u64 {
    if address != 0 {
        // MAP_FIXED would have to honour the address; the heap cannot.
        return error(ENOSYS);
    }
    let length = ((length as usize) + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);
    let Ok(layout) = Layout::from_size_align(length.max(PAGE_SIZE), PAGE_SIZE) else {
        return error(ENOSYS);
    };
    let memory = crate::allocator::ALLOCATOR.alloc_with_options(layout);
    if memory.is_null() {
        return error(ENOSYS);
    }
    unsafe { ptr::write_bytes(memory, 0, length) };
    let prot = flags;
    let _ = prot;
    memory as u64
}

/// `brk` grows one block the OS set aside the first time the app asks.
fn brk(request: u64) -> u64 {
    let mut end = HEAP_END.load(Ordering::Relaxed);
    if end == 0 {
        const HEAP: usize = 16 * 1024 * 1024;
        let layout = Layout::from_size_align(HEAP, PAGE_SIZE).expect("heap layout");
        let memory = crate::allocator::ALLOCATOR.alloc_with_options(layout);
        if memory.is_null() {
            return 0;
        }
        HEAP_START.store(memory as u64, Ordering::Relaxed);
        end = memory as u64 + HEAP as u64;
        HEAP_END.store(end, Ordering::Relaxed);
    }
    let start = HEAP_START.load(Ordering::Relaxed);
    if request == 0 || request > end {
        return start;
    }
    HEAP_START.store(request, Ordering::Relaxed);
    request
}

fn arch_prctl(operation: u64, address: u64) -> u64 {
    if operation != ARCH_SET_FS {
        return error(ENOSYS);
    }
    write_msr(IA32_FS_BASE, address);
    0
}

fn clock_gettime(timespec: u64) -> u64 {
    let now = timer::nanoseconds();
    let seconds = now / 1_000_000_000;
    let nanos = now % 1_000_000_000;
    unsafe {
        (timespec as *mut u64).write(seconds);
        (timespec as *mut u64).add(1).write(nanos);
    }
    0
}

fn getrandom(buffer: u64, length: u64) -> u64 {
    let mut value = RANDOM.load(Ordering::Relaxed);
    for index in 0..length {
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        unsafe { (buffer as *mut u8).add(index as usize).write(value as u8) };
    }
    RANDOM.store(value, Ordering::Relaxed);
    length
}

fn nanosleep(request: u64) -> u64 {
    let seconds = unsafe { (request as *const u64).read() };
    let nanos = unsafe { (request as *const u64).add(1).read() };
    let deadline = timer::nanoseconds() + seconds * 1_000_000_000 + nanos;
    while timer::nanoseconds() < deadline {}
    0
}

fn uname(buffer: u64) -> u64 {
    // Six fields of 65 bytes (Linux's `struct utsname`); zeros are enough for
    // the parts of std that ask.
    unsafe { ptr::write_bytes(buffer as *mut u8, 0, 6 * 65) };
    0
}

fn prlimit(pid: u64, buffer: u64) -> u64 {
    if buffer != 0 {
        // struct rlimit { rlim_cur, rlim_max }, 16 bytes of zeros.
        unsafe { ptr::write_bytes(buffer as *mut u8, 0, 16) };
    }
    let _ = pid;
    0
}
