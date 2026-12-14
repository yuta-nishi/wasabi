//! The Intel 82574 (e1000e) network card QEMU puts on the PCI bus.
//!
//! The card reaches memory through descriptor rings: the driver writes where a
//! frame's bytes are, the card reads them, and the other way round for frames
//! that arrive. The registers live in a memory window; the rings and the
//! buffers they point at live in ordinary memory the card can reach, which here
//! means the identity-mapped heap.

use crate::info;
use crate::mmio::Window;
use crate::paging::PAGE_SIZE;
use crate::paging::PageTables;
use crate::pci::Bar;
use crate::pci::BusDeviceFunction;
use crate::pci::ConfigSpace;
use crate::result::Result;

/// The registers this driver touches (82574 datasheet, section 10).
const CTRL: usize = 0x0000;
const STATUS: usize = 0x0008;
const IMC: usize = 0x00d8;
const RAL0: usize = 0x5400;
const RAH0: usize = 0x5404;

const CTRL_SLU: u32 = 1 << 6;
const CTRL_RST: u32 = 1 << 26;
const STATUS_LINK_UP: u32 = 1 << 1;

/// The network controller on the bus, once its window is mapped.
pub struct Device {
    registers: Window,
    mac: [u8; 6],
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
    Ok(Device { registers, mac })
}

impl Device {
    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    pub fn link_up(&self) -> bool {
        self.registers.at::<u32>(STATUS).read() & STATUS_LINK_UP != 0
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
