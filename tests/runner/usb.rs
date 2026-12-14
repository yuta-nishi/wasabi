use wasabi::usb::control::CLASS_INTERFACE;
use wasabi::usb::control::SET_PROTOCOL;
use wasabi::usb::control::Setup;
use wasabi::usb::descriptor::CONFIGURATION;
use wasabi::usb::descriptor::ConfigurationDescriptor;
use wasabi::usb::descriptor::DeviceDescriptor;
use wasabi::usb::descriptor::EndpointDescriptor;
use wasabi::usb::descriptor::InterfaceDescriptor;
use wasabi::usb::descriptor::descriptors;
use wasabi::usb::hid::byte;
use wasabi::usb::hid::newly_pressed;
use wasabi::usb::hid::usages;
use wasabi::usb::report::Field;
use wasabi::usb::report::fields;
use wasabi::usb::tablet::Buttons;
use wasabi::usb::tablet::State;
use wasabi::usb::tablet::Tablet;

/// The QEMU USB keyboard's device descriptor, as the controller returned it.
const KEYBOARD_DEVICE: &[u8] = &[
    0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x40, 0x27, 0x06, 0x01, 0x00, 0x00, 0x01,
    0x01, 0x02, 0x00, 0x01,
];

/// Its configuration: header, interface, HID descriptor and one endpoint.
const KEYBOARD_CONFIGURATION: &[u8] = &[
    0x09, 0x02, 0x22, 0x00, 0x01, 0x01, 0x08, 0xa0, 0x32, // configuration
    0x09, 0x04, 0x00, 0x00, 0x01, 0x03, 0x01, 0x01, 0x00, // interface
    0x09, 0x21, 0x11, 0x01, 0x00, 0x01, 0x22, 0x3f, 0x00, // HID
    0x07, 0x05, 0x81, 0x03, 0x08, 0x00, 0x07, // endpoint
];

pub fn the_device_descriptor_says_which_keyboard_it_is() {
    let descriptor = DeviceDescriptor::from_bytes(KEYBOARD_DEVICE)
        .expect("the descriptor should parse");
    assert_eq!(descriptor.usb_version, 0x0200);
    assert_eq!(descriptor.class, 0x00);
    assert_eq!(descriptor.max_packet_size, 64);
    assert_eq!(descriptor.vendor_id, 0x0627);
    assert_eq!(descriptor.product_id, 0x0001);
    assert_eq!(descriptor.number_of_configurations, 1);
}

pub fn a_truncated_descriptor_is_rejected() {
    assert!(DeviceDescriptor::from_bytes(&KEYBOARD_DEVICE[..10]).is_none());
    assert!(ConfigurationDescriptor::from_bytes(&KEYBOARD_CONFIGURATION[..5]).is_none());
    assert!(InterfaceDescriptor::from_bytes(&KEYBOARD_CONFIGURATION[9..12]).is_none());
    assert!(EndpointDescriptor::from_bytes(&KEYBOARD_CONFIGURATION[27..30]).is_none());
}

pub fn the_configuration_holds_the_interface_and_the_endpoint() {
    let configuration = ConfigurationDescriptor::from_bytes(KEYBOARD_CONFIGURATION)
        .expect("the configuration should parse");
    assert_eq!(configuration.total_length, 34);
    assert_eq!(configuration.number_of_interfaces, 1);
    assert_eq!(configuration.configuration_value, 1);
    assert_eq!(configuration.max_power, 0x32);

    let mut interface = None;
    let mut endpoint = None;
    for raw in descriptors(KEYBOARD_CONFIGURATION) {
        match raw.kind {
            4 => interface = InterfaceDescriptor::from_bytes(raw.bytes),
            5 => endpoint = EndpointDescriptor::from_bytes(raw.bytes),
            _ => {}
        }
    }

    let interface = interface.expect("an interface descriptor");
    assert_eq!(interface.interface_number, 0);
    assert_eq!(interface.class, 0x03); // HID
    assert_eq!(interface.subclass, 0x01); // boot interface
    assert_eq!(interface.protocol, 0x01); // keyboard
    assert_eq!(interface.number_of_endpoints, 1);

    let endpoint = endpoint.expect("an endpoint descriptor");
    assert_eq!(endpoint.address, 0x81);
    assert!(endpoint.direction_in());
    assert_eq!(endpoint.number(), 1);
    assert_eq!(endpoint.transfer_type(), 3); // interrupt
    assert_eq!(endpoint.max_packet_size, 8);
    assert_eq!(endpoint.interval, 7);
}

pub fn a_broken_length_ends_the_walk() {
    // The first descriptor claims thirteen bytes but only nine follow.
    let broken = &[0x0d, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(descriptors(broken).count(), 0);
}

pub fn usage_codes_become_characters() {
    // One key in a report: modifiers in byte 0, the usage in byte 2.
    let key = |usage: u8, modifiers: u8| {
        newly_pressed(
            &[modifiers, 0x00, usage, 0x00, 0x00, 0x00, 0x00, 0x00],
            &[0; 6],
        )[0]
    };
    assert_eq!(key(0x04, 0x00), Some('a'));
    assert_eq!(key(0x04, 0x02), Some('A'));
    assert_eq!(key(0x1e, 0x00), Some('1'));
    assert_eq!(key(0x1e, 0x02), Some('!'));
    assert_eq!(key(0x2c, 0x00), Some(' '));
    assert_eq!(key(0x28, 0x00), Some('\n'));
    assert_eq!(key(0x00, 0x00), None);
    assert_eq!(key(0x68, 0x00), None);
}

pub fn a_report_carries_the_keys_that_are_held() {
    // Shift held, then the letter b, then nothing else.
    let report = [0x02, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00];
    let decoded = newly_pressed(&report, &[0; 6]);
    assert_eq!(decoded[0], Some('B'));
    assert!(decoded[1..].iter().all(Option::is_none));

    // A short report has nothing to say.
    assert!(
        newly_pressed(&[0x00, 0x00], &[0; 6])
            .iter()
            .all(Option::is_none)
    );
}

pub fn holding_a_key_does_not_type_it_again() {
    // The letter b is held: the keyboard keeps reporting the same key.
    let report = [0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut previous = [0u8; 6];
    let first = newly_pressed(&report, &previous);
    assert_eq!(first[0], Some('b'));

    previous = usages(&report);
    let again = newly_pressed(&report, &previous);
    assert!(again.iter().all(Option::is_none));

    // A second key while the first is still held is typed.
    let both = [0x00, 0x00, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00];
    let keys = newly_pressed(&both, &previous);
    assert_eq!(keys[0], None);
    assert_eq!(keys[1], Some('c'));
}

pub fn enter_reaches_the_line_buffer_as_a_return() {
    assert_eq!(byte('\n'), Some(b'\r'));
    assert_eq!(byte('a'), Some(b'a'));
    assert_eq!(byte('\u{e9}'), None);
}

pub fn only_shift_changes_the_case() {
    // Byte 0 is a bitmap: bit 0 is left ctrl, bits 1 and 5 are the shifts.
    let letter_b = 0x05;
    let report =
        |modifiers: u8| [modifiers, 0x00, letter_b, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(newly_pressed(&report(0x00), &[0; 6])[0], Some('b'));
    assert_eq!(newly_pressed(&report(0x02), &[0; 6])[0], Some('B'));
    assert_eq!(newly_pressed(&report(0x20), &[0; 6])[0], Some('B'));
    assert_eq!(newly_pressed(&report(0x01), &[0; 6])[0], Some('b'));
}

pub fn a_setup_packet_places_each_field_in_its_byte() {
    // GET_DESCRIPTOR: device to host, standard, device; the type sits in the
    // high half of the value, and the length comes last.
    let descriptor = Setup::get_descriptor(CONFIGURATION, 0, 34);
    assert_eq!(
        descriptor.word(),
        0x80u64 | (0x06 << 8) | (0x02 << 24) | (34 << 48)
    );

    // SET_PROTOCOL: host to device, class, interface; the interface in the
    // index.
    let protocol = Setup::new(CLASS_INTERFACE, SET_PROTOCOL, 0, 1);
    assert_eq!(protocol.word(), 0x21 | (0x0b << 8) | (0x01 << 32));
}

/// The QEMU tablet's report descriptor, as the device returned it: five
/// buttons, X and Y at 16 bits, then a wheel.
const TABLET_REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x05, 0x09, 0x19, 0x01,
    0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x95, 0x05, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01,
    0x75, 0x03, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xff,
    0x7f, 0x35, 0x00, 0x46, 0xff, 0x7f, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0x05, 0x01,
    0x09, 0x38, 0x15, 0x81, 0x25, 0x7f, 0x35, 0x00, 0x45, 0x00, 0x75, 0x08, 0x95, 0x01,
    0x81, 0x06, 0xc0, 0xc0,
];

pub fn a_report_descriptor_lays_out_its_fields() {
    let fields = fields(TABLET_REPORT_DESCRIPTOR);
    // Five buttons, one bit each, from bit 0.
    for (index, field) in fields[..5].iter().enumerate() {
        assert_eq!(field.usage_page, 0x09);
        assert_eq!(field.usage as usize, index + 1);
        assert_eq!(field.offset, index);
        assert_eq!(field.size, 1);
    }
    // The three padding bits after the buttons push X to bit 8.
    assert_eq!(fields[5].usage_page, 0x01);
    assert_eq!(fields[5].usage, 0x30);
    assert_eq!(fields[5].offset, 8);
    assert_eq!(fields[5].size, 16);
    assert_eq!(fields[6].usage, 0x31);
    assert_eq!(fields[6].offset, 24);
    // The wheel ends the report.
    assert_eq!(fields[7].usage, 0x38);
    assert_eq!(fields[7].offset, 40);
    assert_eq!(fields[7].size, 8);
    assert_eq!(fields.len(), 8);
}

pub fn a_field_reads_bits_across_a_byte() {
    let field = Field {
        usage_page: 0x01,
        usage: 0x30,
        offset: 4,
        size: 12,
    };
    assert_eq!(field.value(&[0x12, 0x34]), Some(0x341));
    // A report too short for the field says nothing.
    assert_eq!(field.value(&[0x12]), None);
}

pub fn a_tablet_report_holds_buttons_and_a_pointer() {
    let tablet = Tablet::new(TABLET_REPORT_DESCRIPTOR).expect("a tablet descriptor");
    let report = [0b100, 0x34, 0x12, 0xcd, 0xab, 0x00, 0x00, 0x00];
    assert_eq!(
        tablet.decode(&report),
        Some(State {
            buttons: Buttons(0b100),
            x: 0x1234,
            y: 0xabcd,
        })
    );
}

pub fn a_held_button_has_a_name() {
    extern crate alloc;
    use alloc::format;

    assert_eq!(format!("{}", Buttons(0b001)), "left");
    assert_eq!(format!("{}", Buttons(0b101)), "left+middle");
    assert_eq!(format!("{}", Buttons(0b111)), "left+right+middle");
    assert_eq!(format!("{}", Buttons(0)), "-");
}

pub fn tablet_coordinates_become_pixels() {
    let centre = State {
        buttons: Buttons(0),
        x: 16384,
        y: 8192,
    };
    assert_eq!(centre.pixels(1280, 800), (640, 200));

    // The far corner stays on the screen instead of one pixel past it.
    let corner = State {
        buttons: Buttons(0),
        x: 32767,
        y: 32767,
    };
    assert_eq!(corner.pixels(1280, 800), (1279, 799));
}
