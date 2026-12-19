//! padlinkd — PadLink receiver for Crossbar OS.
//!
//! Listens for PadLink packets over UDP and exposes each phone as a virtual
//! gamepad through /dev/uinput. The virtual pad uses the Xbox 360 (xpad)
//! button/axis layout and USB IDs, so SDL, RetroArch-free standalone
//! emulators (PCSX2, DuckStation, Dolphin, PPSSPP, ...) and Crossbar itself
//! pick it up automatically with a correct mapping.
//!
//! Wire protocol (see PROTOCOL.md):
//!   discovery  : phone broadcasts "PADLINK?"  -> reply "PADLINK! <host> <ver>"
//!   state (v1) : 20-byte little-endian packet
//!       0..2  magic  b"PL"
//!       2     version = 1
//!       3     slot (0..=3) — one virtual pad per slot
//!       4..8  u32 buttons bitmask (BTN_* bits below)
//!       8..20 i16 x6: LX, LY, RX, RY, L2, R2
//!             sticks -32768..32767 (up = negative Y), triggers 0..32767

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode,
    UinputAbsSetup,
};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

pub const PROTOCOL_VERSION: u8 = 1;
pub const DEFAULT_PORT: u16 = 47800;
const MAX_SLOTS: u8 = 4;
/// Release everything if a phone goes quiet (screen off, Wi-Fi drop).
const NEUTRAL_AFTER: Duration = Duration::from_millis(750);
/// Remove the virtual pad entirely after a long silence.
const REMOVE_AFTER: Duration = Duration::from_secs(120);

// Button bits (PS2 naming, as laid out on the PadLink phone UI).
pub const B_CROSS: u32 = 1 << 0;
pub const B_CIRCLE: u32 = 1 << 1;
pub const B_SQUARE: u32 = 1 << 2;
pub const B_TRIANGLE: u32 = 1 << 3;
pub const B_L1: u32 = 1 << 4;
pub const B_R1: u32 = 1 << 5;
pub const B_L3: u32 = 1 << 6;
pub const B_R3: u32 = 1 << 7;
pub const B_SELECT: u32 = 1 << 8;
pub const B_START: u32 = 1 << 9;
pub const B_HOME: u32 = 1 << 10;
pub const B_UP: u32 = 1 << 11;
pub const B_DOWN: u32 = 1 << 12;
pub const B_LEFT: u32 = 1 << 13;
pub const B_RIGHT: u32 = 1 << 14;

/// PS2 button -> xpad key code. Linux quirk: BTN_X (=BTN_NORTH, 0x133) is
/// what xpad reports for the *left* face button and BTN_Y (=BTN_WEST, 0x134)
/// for the *top* one, so we mirror xpad exactly.
const BUTTON_MAP: [(u32, KeyCode); 11] = [
    (B_CROSS, KeyCode::BTN_SOUTH),
    (B_CIRCLE, KeyCode::BTN_EAST),
    (B_SQUARE, KeyCode::BTN_NORTH),
    (B_TRIANGLE, KeyCode::BTN_WEST),
    (B_L1, KeyCode::BTN_TL),
    (B_R1, KeyCode::BTN_TR),
    (B_L3, KeyCode::BTN_THUMBL),
    (B_R3, KeyCode::BTN_THUMBR),
    (B_SELECT, KeyCode::BTN_SELECT),
    (B_START, KeyCode::BTN_START),
    (B_HOME, KeyCode::BTN_MODE),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PadState {
    pub slot: u8,
    pub buttons: u32,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub l2: i16,
    pub r2: i16,
}

pub fn parse_packet(buf: &[u8]) -> Option<PadState> {
    if buf.len() < 20 || &buf[0..2] != b"PL" || buf[2] != PROTOCOL_VERSION {
        return None;
    }
    let slot = buf[3];
    if slot >= MAX_SLOTS {
        return None;
    }
    let i16_at = |o: usize| i16::from_le_bytes([buf[o], buf[o + 1]]);
    Some(PadState {
        slot,
        buttons: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
        lx: i16_at(8),
        ly: i16_at(10),
        rx: i16_at(12),
        ry: i16_at(14),
        l2: i16_at(16),
        r2: i16_at(18),
    })
}

/// Encode (used by tests and by `padlinkd --selftest`).
pub fn encode_packet(s: &PadState) -> [u8; 20] {
    let mut b = [0u8; 20];
    b[0..2].copy_from_slice(b"PL");
    b[2] = PROTOCOL_VERSION;
    b[3] = s.slot;
    b[4..8].copy_from_slice(&s.buttons.to_le_bytes());
    for (i, v) in [s.lx, s.ly, s.rx, s.ry, s.l2, s.r2].iter().enumerate() {
        b[8 + i * 2..10 + i * 2].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// Trigger 0..32767 -> xpad 0..255
fn trigger(v: i16) -> i32 {
    (v.max(0) as i32 * 255 / 32767).clamp(0, 255)
}

fn hat(neg: bool, pos: bool) -> i32 {
    match (neg, pos) {
        (true, false) => -1,
        (false, true) => 1,
        _ => 0,
    }
}

fn state_events(s: &PadState) -> Vec<InputEvent> {
    let mut ev = Vec::with_capacity(20);
    for (bit, key) in BUTTON_MAP {
        ev.push(InputEvent::new(
            EventType::KEY.0,
            key.code(),
            (s.buttons & bit != 0) as i32,
        ));
    }
    let abs = |code: AbsoluteAxisCode, v: i32| InputEvent::new(EventType::ABSOLUTE.0, code.0, v);
    ev.push(abs(AbsoluteAxisCode::ABS_X, s.lx as i32));
    ev.push(abs(AbsoluteAxisCode::ABS_Y, s.ly as i32));
    ev.push(abs(AbsoluteAxisCode::ABS_RX, s.rx as i32));
    ev.push(abs(AbsoluteAxisCode::ABS_RY, s.ry as i32));
    ev.push(abs(AbsoluteAxisCode::ABS_Z, trigger(s.l2)));
    ev.push(abs(AbsoluteAxisCode::ABS_RZ, trigger(s.r2)));
    ev.push(abs(
        AbsoluteAxisCode::ABS_HAT0X,
        hat(s.buttons & B_LEFT != 0, s.buttons & B_RIGHT != 0),
    ));
    ev.push(abs(
        AbsoluteAxisCode::ABS_HAT0Y,
        hat(s.buttons & B_UP != 0, s.buttons & B_DOWN != 0),
    ));
    ev
}

fn make_pad(slot: u8) -> std::io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for (_, k) in BUTTON_MAP {
        keys.insert(k);
    }
    let stick = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
    let trig = AbsInfo::new(0, 0, 255, 0, 0, 0);
    let hatinfo = AbsInfo::new(0, -1, 1, 0, 0, 0);
    let name = format!("PadLink Pad {} (X-Box 360 layout)", slot + 1);
    let mut b = VirtualDevice::builder()?
        .name(&name)
        // Microsoft X-Box 360 pad IDs so SDL's controller DB maps it.
        .input_id(InputId::new(BusType::BUS_USB, 0x045e, 0x028e, 0x0110))
        .with_keys(&keys)?;
    for (code, info) in [
        (AbsoluteAxisCode::ABS_X, stick),
        (AbsoluteAxisCode::ABS_Y, stick),
        (AbsoluteAxisCode::ABS_RX, stick),
        (AbsoluteAxisCode::ABS_RY, stick),
        (AbsoluteAxisCode::ABS_Z, trig),
        (AbsoluteAxisCode::ABS_RZ, trig),
        (AbsoluteAxisCode::ABS_HAT0X, hatinfo),
        (AbsoluteAxisCode::ABS_HAT0Y, hatinfo),
    ] {
        b = b.with_absolute_axis(&UinputAbsSetup::new(code, info))?;
    }
    b.build()
}

struct Slot {
    dev: VirtualDevice,
    last: PadState,
    seen: Instant,
    neutral: bool,
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "crossbar".into())
}

fn main() {
    let mut port = DEFAULT_PORT;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-p" | "--port" => {
                port = args
                    .next()
                    .and_then(|p| p.parse().ok())
                    .expect("--port needs a number")
            }
            "-h" | "--help" => {
                println!("padlinkd [-p PORT]   (default {DEFAULT_PORT}/udp)");
                return;
            }
            _ => {}
        }
    }

    let sock = UdpSocket::bind(("0.0.0.0", port)).expect("bind UDP port");
    sock.set_broadcast(true).ok();
    sock.set_read_timeout(Some(Duration::from_millis(100))).ok();
    eprintln!("padlinkd: listening on 0.0.0.0:{port}/udp");

    let host = hostname();
    let mut slots: HashMap<u8, Slot> = HashMap::new();
    let mut buf = [0u8; 512];
    let mut last_fail: Option<Instant> = None;

    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                let pkt = &buf[..n];
                if pkt.starts_with(b"PADLINK?") {
                    let reply = format!("PADLINK! {host} {PROTOCOL_VERSION} {port}");
                    let _ = sock.send_to(reply.as_bytes(), from);
                    continue;
                }
                let Some(state) = parse_packet(pkt) else { continue };
                if !slots.contains_key(&state.slot) {
                    if last_fail.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                        continue;
                    }
                    match make_pad(state.slot) {
                        Ok(dev) => {
                            eprintln!("padlinkd: pad {} connected from {from}", state.slot + 1);
                            slots.insert(
                                state.slot,
                                Slot {
                                    dev,
                                    last: PadState::default(),
                                    seen: Instant::now(),
                                    neutral: true,
                                },
                            );
                        }
                        Err(e) => {
                            eprintln!("padlinkd: cannot create uinput device: {e} (is the uinput module loaded?)");
                            last_fail = Some(Instant::now());
                            continue;
                        }
                    }
                }
                let s = slots.get_mut(&state.slot).unwrap();
                s.seen = Instant::now();
                s.neutral = false;
                if state != s.last {
                    if let Err(e) = s.dev.emit(&state_events(&state)) {
                        eprintln!("padlinkd: emit failed: {e}");
                    }
                    s.last = state;
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => eprintln!("padlinkd: recv error: {e}"),
        }

        // Safety: neutralise silent pads, drop long-gone ones.
        let now = Instant::now();
        slots.retain(|slot, s| {
            let idle = now.duration_since(s.seen);
            if idle > REMOVE_AFTER {
                eprintln!("padlinkd: pad {} removed (idle)", slot + 1);
                return false;
            }
            if idle > NEUTRAL_AFTER && !s.neutral {
                let n = PadState { slot: *slot, ..Default::default() };
                let _ = s.dev.emit(&state_events(&n));
                s.last = n;
                s.neutral = true;
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let s = PadState {
            slot: 2,
            buttons: B_CROSS | B_START | B_LEFT,
            lx: -32768,
            ly: 1234,
            rx: 32767,
            ry: -5,
            l2: 32767,
            r2: 0,
        };
        assert_eq!(parse_packet(&encode_packet(&s)), Some(s));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_packet(b"hello"), None);
        let mut p = encode_packet(&PadState::default());
        p[2] = 9;
        assert_eq!(parse_packet(&p), None);
        let mut p = encode_packet(&PadState::default());
        p[3] = 7;
        assert_eq!(parse_packet(&p), None);
    }

    #[test]
    fn triggers_and_hat() {
        assert_eq!(trigger(32767), 255);
        assert_eq!(trigger(-100), 0);
        assert_eq!(hat(true, false), -1);
        assert_eq!(hat(true, true), 0);
    }
}
