/// The eight bytes a control transfer's setup stage carries (USB 2.0, 9.3).
///
/// The top bit of `request_type` is the direction: 1 asks the device for data
/// (like `GET_DESCRIPTOR`), 0 sends a request that carries none. The rest of
/// the byte says who the request is for and which kind it is.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
}

/// `bmRequestType` for the requests this OS sends (USB 2.0, 9.3.1; HID 1.11,
/// 7.2): direction, type and recipient in one byte.
pub const DEVICE_TO_HOST: u8 = 0x80;
pub const STANDARD_DEVICE: u8 = 0x00;
pub const STANDARD_INTERFACE: u8 = 0x01;
pub const CLASS_INTERFACE: u8 = 0x21;

/// `bRequest` values (USB 2.0, table 9-4; HID 1.11, 7.2). `SET_INTERFACE` is a
/// standard request and `SET_PROTOCOL` a class one, but both are numbered 0x0b.
pub const GET_DESCRIPTOR: u8 = 0x06;
pub const SET_CONFIGURATION: u8 = 0x09;
pub const SET_INTERFACE: u8 = 0x0b;
pub const SET_PROTOCOL: u8 = 0x0b;

impl Setup {
    /// A request with no data stage.
    pub fn new(request_type: u8, request: u8, value: u16, index: u16) -> Self {
        Self {
            request_type,
            request,
            value,
            index,
            length: 0,
        }
    }

    /// The same request, asking for `length` bytes of data.
    pub fn with_length(mut self, length: u16) -> Self {
        self.length = length;
        self
    }

    /// `GET_DESCRIPTOR` (USB 2.0, 9.4.3): `value` names the type and index.
    pub fn get_descriptor(descriptor_type: u8, index: u16, length: u16) -> Self {
        Self {
            request_type: DEVICE_TO_HOST | STANDARD_DEVICE,
            request: GET_DESCRIPTOR,
            value: (u16::from(descriptor_type) << 8) | index,
            index: 0,
            length,
        }
    }

    /// The setup packet as the little-endian word the Setup Stage TRB carries
    /// (xHCI 6.4.1.2.1).
    pub fn word(self) -> u64 {
        u64::from(self.request_type)
            | u64::from(self.request) << 8
            | u64::from(self.value) << 16
            | u64::from(self.index) << 32
            | u64::from(self.length) << 48
    }

    /// How many bytes the data stage moves, zero when there is none.
    pub fn length(self) -> u32 {
        u32::from(self.length)
    }
}
