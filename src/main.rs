#![no_std]
#![no_main]

use core::panic::PanicInfo;
use wasabi::arch::exceptions;
use wasabi::error;
use wasabi::info;
use wasabi::init::init_basic_runtime;
use wasabi::init::init_interrupts;
use wasabi::init::init_paging;
use wasabi::init::init_pci;
use wasabi::init::init_screen;
use wasabi::init::init_serial;
use wasabi::init::init_timer;
use wasabi::init::init_xhci;
use wasabi::memory::paging;
use wasabi::qemu::QemuExitCode;
use wasabi::qemu::exit_qemu;
use wasabi::uefi::EfiHandle;
use wasabi::uefi::EfiMemoryType;
use wasabi::uefi::EfiStatus;
use wasabi::uefi::EfiSystemTable;
use wasabi::uefi::locate_loaded_image_protocol;

#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(
    image_handle: EfiHandle,
    efi_system_table: &EfiSystemTable,
) -> EfiStatus {
    init_serial().expect("initializing the serial port failed");
    init_screen(efi_system_table).expect("init_screen failed");
    let loaded_image = locate_loaded_image_protocol(image_handle, efi_system_table)
        .expect("locate_loaded_image_protocol failed");
    info!(
        "image: base={:#018x} size={:#x}",
        loaded_image.image_base as usize, loaded_image.image_size
    );
    let memory_map = init_basic_runtime(image_handle, efi_system_table);
    let conventional_pages: u64 = memory_map
        .iter()
        .filter(|descriptor| {
            descriptor.memory_type() == EfiMemoryType::CONVENTIONAL_MEMORY
        })
        .map(|descriptor| descriptor.number_of_pages())
        .sum();
    info!(
        "memory: {conventional_pages} pages = {} MiB",
        conventional_pages * paging::PAGE_SIZE / 1024 / 1024
    );
    exceptions::init();

    init_timer(efi_system_table).expect("initializing the timer failed");

    let mut tables = init_paging(&memory_map);
    tables.switch();
    info!("paging: switched to our own tables");

    let registers =
        init_pci(efi_system_table, &mut tables).expect("listing the PCI devices failed");
    init_xhci(registers, tables);

    init_interrupts(1_000).expect("initializing the timer interrupt failed");

    if wasabi::app::APP.is_empty() {
        // Without an app the OS keeps its own serial console.
        wasabi::input::spawn_console();
        wasabi::executor::run()
    }
    wasabi::app::syscall::init();
    wasabi::app::loader::run(wasabi::app::APP, wasabi::app::APP_ARGS)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    error!("{info}");
    exit_qemu(QemuExitCode::Fail);
}
