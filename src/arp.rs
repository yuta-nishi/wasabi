//! ARP (RFC 826): asking who on the local link owns an IPv4 address.

use crate::e1000;
use crate::info;
use crate::result::Result;
use crate::timer;

const ETHERTYPE_ARP: u16 = 0x0806;
/// Ethernet header (14) plus the ARP payload for IPv4 over Ethernet (28).
const LENGTH: usize = 42;

/// An ARP request for `target_ip`, sent from `source_mac` / `source_ip`.
pub fn request(
    source_mac: [u8; 6],
    source_ip: [u8; 4],
    target_ip: [u8; 4],
) -> [u8; LENGTH] {
    let mut frame = [0u8; LENGTH];
    frame[0..6].copy_from_slice(&[0xff; 6]);
    frame[6..12].copy_from_slice(&source_mac);
    frame[12..14].copy_from_slice(&ETHERTYPE_ARP.to_be_bytes());
    frame[14..16].copy_from_slice(&1u16.to_be_bytes());
    frame[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
    frame[18] = 6;
    frame[19] = 4;
    frame[20..22].copy_from_slice(&1u16.to_be_bytes());
    frame[22..28].copy_from_slice(&source_mac);
    frame[28..32].copy_from_slice(&source_ip);
    frame[38..42].copy_from_slice(&target_ip);
    frame
}

/// The sender of an ARP reply, if `frame` is one.
pub fn reply(frame: &[u8]) -> Option<([u8; 6], [u8; 4])> {
    if frame.len() < LENGTH {
        return None;
    }
    if u16::from_be_bytes([frame[12], frame[13]]) != ETHERTYPE_ARP {
        return None;
    }
    if u16::from_be_bytes([frame[20], frame[21]]) != 2 {
        return None;
    }
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&frame[22..28]);
    let mut ip = [0u8; 4];
    ip.copy_from_slice(&frame[28..32]);
    Some((mac, ip))
}

/// Asks QEMU's user-network gateway for its hardware address and waits for the
/// answer.
pub fn probe(device: &mut e1000::Device) -> Result<()> {
    let ours = [10, 0, 2, 15];
    let gateway = [10, 0, 2, 2];
    device
        .send(&request(device.mac(), ours, gateway))
        .ok_or("sending the ARP request failed")?;
    let deadline = timer::nanoseconds() + 200_000_000;
    let mut frame = [0u8; 1600];
    while timer::nanoseconds() < deadline {
        if let Some(length) = device.receive(&mut frame) {
            if let Some((mac, ip)) = reply(&frame[..length]) {
                info!(
                    "arp: {}.{}.{}.{} is at {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                    ip[0],
                    ip[1],
                    ip[2],
                    ip[3],
                    mac[0],
                    mac[1],
                    mac[2],
                    mac[3],
                    mac[4],
                    mac[5]
                );
                return Ok(());
            }
        }
    }
    Err("no ARP reply")
}
