//! The Intel 82574 (e1000e) network card QEMU puts on the PCI bus.
//!
//! The card reaches memory through descriptor rings: the driver writes where a
//! frame's bytes are, the card reads them, and the other way round for frames
//! that arrive. The registers live in a memory window; the rings and the
//! buffers they point at live in ordinary memory the card can reach, which here
//! means the identity-mapped heap.

use crate::allocator::ALLOCATOR;
use crate::info;
use crate::mmio::Window;
use crate::paging::PAGE_SIZE;
use crate::paging::PageTables;
use crate::pci::Bar;
use crate::pci::BusDeviceFunction;
use crate::pci::ConfigSpace;
use crate::result::Result;
use crate::timer;
use alloc::alloc::Layout;
use core::mem::size_of;
use core::ptr;

/// The registers this driver touches (82574 datasheet, section 10).
const CTRL: usize = 0x0000;
const STATUS: usize = 0x0008;
const IMC: usize = 0x00d8;
const RCTL: usize = 0x0100;
const TCTL: usize = 0x0400;
const TIPG: usize = 0x0410;
const RDBAL: usize = 0x2800;
const RDBAH: usize = 0x2804;
const RDLEN: usize = 0x2808;
const RDH: usize = 0x2810;
const RDT: usize = 0x2818;
const TDBAL: usize = 0x3800;
const TDBAH: usize = 0x3804;
const TDLEN: usize = 0x3808;
const TDH: usize = 0x3810;
const TDT: usize = 0x3818;
const RAL0: usize = 0x5400;
const RAH0: usize = 0x5404;

/// Receive control: receive on, accept broadcast, strip the CRC.
const RCTL_ENABLE: u32 = (1 << 1) | (1 << 15) | (1 << 26);
/// Transmit control: transmit on, pad short frames, one collision window.
const TCTL_ENABLE: u32 = (1 << 1) | (1 << 3) | (1 << 4) | (0x40 << 12);

const RX_COUNT: usize = 32;
const TX_COUNT: usize = 8;
const BUFFER_SIZE: usize = 2048;

const RX_DD: u8 = 0x01;
const TX_CMD_EOP: u8 = 0x01;
const TX_CMD_IFCS: u8 = 0x02;
const TX_CMD_RS: u8 = 0x08;
const TX_DD: u8 = 0x01;

const CTRL_SLU: u32 = 1 << 6;
const CTRL_RST: u32 = 1 << 26;
const STATUS_LINK_UP: u32 = 1 << 1;

/// One receive descriptor (82574 datasheet, section 7.1.6).
#[repr(C)]
struct RxDescriptor {
    buffer: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

/// One transmit descriptor (82574 datasheet, section 7.2.3).
#[repr(C)]
struct TxDescriptor {
    buffer: u64,
    length: u16,
    cso: u8,
    command: u8,
    status: u8,
    css: u8,
    special: u16,
}

/// The network controller on the bus, once its window is mapped.
pub struct Device {
    registers: Window,
    mac: [u8; 6],
    rx_descriptors: *mut RxDescriptor,
    rx_buffers: *mut u8,
    tx_descriptors: *mut TxDescriptor,
    tx_buffers: *mut u8,
    rx_next: usize,
    tx_next: usize,
}

pub fn init(
    pci: &ConfigSpace,
    address: BusDeviceFunction,
    tables: &mut PageTables,
) -> Result<Device> {
    let Some(Bar::Memory {
        address: window,
        size,
        prefetchable,
    }) = pci.bar(address, 0)
    else {
        return Err("the network card has no memory BAR0");
    };
    if prefetchable {
        crate::warn!("e1000: the register window is marked prefetchable");
    }
    for page in 0..size.div_ceil(PAGE_SIZE) {
        let offset = page * PAGE_SIZE;
        tables.map_page_uncached(window + offset, window + offset);
    }
    // Memory space and bus mastering: the card must reach the rings itself.
    pci.enable(address);

    // SAFETY: BAR0 is the card's register window, mapped above uncached.
    let registers = unsafe { Window::new(window) };

    registers.at::<u32>(CTRL).write(CTRL_RST);
    let mut spins = 0;
    while registers.at::<u32>(CTRL).read() & CTRL_RST != 0 && spins < 1_000_000 {
        spins += 1;
    }

    // Polling only: no interrupt line is claimed.
    let _ = spins;
    // Bring the link up and give the card a moment to report it.
    let control = registers.at::<u32>(CTRL).read();
    registers.at::<u32>(CTRL).write(control | CTRL_SLU);
    registers.at::<u32>(IMC).write(u32::MAX);

    let low = registers.at::<u32>(RAL0).read();
    let high = registers.at::<u32>(RAH0).read();
    let mut mac = [0u8; 6];
    mac[..4].copy_from_slice(&low.to_le_bytes());
    mac[4..].copy_from_slice(&high.to_le_bytes()[..2]);

    let deadline = crate::timer::nanoseconds() + 50_000_000;
    while registers.at::<u32>(STATUS).read() & STATUS_LINK_UP == 0
        && crate::timer::nanoseconds() < deadline
    {}
    let status = registers.at::<u32>(STATUS).read();
    info!(
        "e1000: 82574 at {address}, BAR0 {window:#018x} ({size} bytes), MAC {}, link {}",
        Mac(mac),
        if status & STATUS_LINK_UP != 0 {
            "up"
        } else {
            "down"
        }
    );
    let (rx_descriptors, rx_buffers, tx_descriptors, tx_buffers) = rings()?;
    // SAFETY: the rings are fresh memory the card reaches through these
    // addresses, and nothing else writes them.
    unsafe {
        for index in 0..RX_COUNT {
            let descriptor = &mut *rx_descriptors.add(index);
            descriptor.buffer = rx_buffers.add(index * BUFFER_SIZE) as u64;
            descriptor.status = 0;
            descriptor.length = 0;
        }
        for index in 0..TX_COUNT {
            let descriptor = &mut *tx_descriptors.add(index);
            descriptor.buffer = tx_buffers.add(index * BUFFER_SIZE) as u64;
            descriptor.status = TX_DD;
            descriptor.command = 0;
        }
    }
    let rx = rx_descriptors as u64;
    let tx = tx_descriptors as u64;
    registers.at::<u32>(RDBAL).write(rx as u32);
    registers.at::<u32>(RDBAH).write((rx >> 32) as u32);
    registers
        .at::<u32>(RDLEN)
        .write((RX_COUNT * size_of::<RxDescriptor>()) as u32);
    registers.at::<u32>(RDH).write(0);
    registers.at::<u32>(RDT).write((RX_COUNT - 1) as u32);
    registers.at::<u32>(RCTL).write(RCTL_ENABLE);
    registers.at::<u32>(TDBAL).write(tx as u32);
    registers.at::<u32>(TDBAH).write((tx >> 32) as u32);
    registers
        .at::<u32>(TDLEN)
        .write((TX_COUNT * size_of::<TxDescriptor>()) as u32);
    registers.at::<u32>(TDH).write(0);
    registers.at::<u32>(TDT).write(0);
    registers.at::<u32>(TIPG).write(0x0060_200a);
    registers.at::<u32>(TCTL).write(TCTL_ENABLE);

    Ok(Device {
        registers,
        mac,
        rx_descriptors,
        rx_buffers,
        tx_descriptors,
        tx_buffers,
        rx_next: 0,
        tx_next: 0,
    })
}

/// Allocates the rings and their buffers as one block: the card reads and
/// writes them through bus addresses, which on this OS are the heap's own.
fn rings() -> Result<(*mut RxDescriptor, *mut u8, *mut TxDescriptor, *mut u8)> {
    let rx_size = RX_COUNT * size_of::<RxDescriptor>();
    let rx_bytes = RX_COUNT * BUFFER_SIZE;
    let tx_size = TX_COUNT * size_of::<TxDescriptor>();
    let tx_bytes = TX_COUNT * BUFFER_SIZE;
    let total = rx_size + rx_bytes + tx_size + tx_bytes;
    let layout = Layout::from_size_align(total, PAGE_SIZE as usize).expect("ring layout");
    let memory = ALLOCATOR.alloc_with_options(layout);
    if memory.is_null() {
        return Err("no memory for the network rings");
    }
    // SAFETY: the offsets stay inside the block we just allocated.
    unsafe {
        ptr::write_bytes(memory, 0, total);
        Ok((
            memory as *mut RxDescriptor,
            memory.add(rx_size),
            memory.add(rx_size + rx_bytes) as *mut TxDescriptor,
            memory.add(rx_size + rx_bytes + tx_size),
        ))
    }
}

impl Device {
    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    pub fn link_up(&self) -> bool {
        self.registers.at::<u32>(STATUS).read() & STATUS_LINK_UP != 0
    }

    /// Sends one Ethernet frame and waits for the card to finish with it.
    pub fn send(&mut self, frame: &[u8]) -> Option<()> {
        if frame.len() > BUFFER_SIZE {
            return None;
        }
        let index = self.tx_next;
        // SAFETY: `index` is inside the TX ring and its buffer is ours.
        unsafe {
            let buffer = self.tx_buffers.add(index * BUFFER_SIZE);
            ptr::copy_nonoverlapping(frame.as_ptr(), buffer, frame.len());
            let descriptor = &mut *self.tx_descriptors.add(index);
            descriptor.buffer = buffer as u64;
            descriptor.length = frame.len() as u16;
            descriptor.cso = 0;
            descriptor.command = TX_CMD_EOP | TX_CMD_IFCS | TX_CMD_RS;
            descriptor.status = 0;
        }
        self.tx_next = (index + 1) % TX_COUNT;
        self.registers.at::<u32>(TDT).write(self.tx_next as u32);
        let deadline = timer::nanoseconds() + 10_000_000;
        while unsafe { (*self.tx_descriptors.add(index)).status } & TX_DD == 0 {
            if timer::nanoseconds() >= deadline {
                return None;
            }
        }
        Some(())
    }

    /// Copies the next received frame into `frame`, if one has arrived.
    pub fn receive(&mut self, frame: &mut [u8]) -> Option<usize> {
        let index = self.rx_next;
        // SAFETY: `index` is inside the RX ring the card writes.
        let descriptor = unsafe { &mut *self.rx_descriptors.add(index) };
        if descriptor.status & RX_DD == 0 {
            return None;
        }
        let length = usize::from(descriptor.length).min(frame.len());
        // SAFETY: the card wrote `length` bytes into this descriptor's buffer.
        unsafe {
            let buffer = self.rx_buffers.add(index * BUFFER_SIZE);
            ptr::copy_nonoverlapping(buffer, frame.as_mut_ptr(), length);
            descriptor.status = 0;
            descriptor.length = 0;
        }
        self.rx_next = (index + 1) % RX_COUNT;
        self.registers.at::<u32>(RDT).write(index as u32);
        Some(length)
    }
}

/// A MAC address written the way the label on the card does.
struct Mac([u8; 6]);

impl core::fmt::Display for Mac {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(":")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
