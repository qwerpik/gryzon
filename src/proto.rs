//! The Compx 16-byte vendor protocol: frames, checked pairs, DPI codecs and button records.
//! Nothing here touches a device.
//!
//! ```text
//! 08 <cmd> <status> <addr hi> <addr lo> <len> <10 data bytes> <checksum>
//! ```
//! All 17 bytes add up to 0x55 (mod 256).

use crate::models::{DpiCodec, Sensor};

pub const REPORT_ID: u8 = 0x08;
pub const FRAME: usize = 17;
pub const CHUNK: usize = 10;

pub mod cmd {
    pub const ONLINE: u8 = 0x03;
    pub const BATTERY: u8 = 0x04;
    pub const WRITE: u8 = 0x07;
    pub const READ: u8 = 0x08;
    pub const CHANGED: u8 = 0x0A;
    pub const GET_PROFILE: u8 = 0x0E;
    pub const SET_PROFILE: u8 = 0x0F;
    pub const IDENTITY: u8 = 0x10;
    pub const FIRMWARE: u8 = 0x12;
    pub const DONGLE_FIRMWARE: u8 = 0x1D;
}

pub mod addr {
    pub const POLLING: u16 = 0x00;
    pub const STAGE_COUNT: u16 = 0x02;
    pub const STAGE_ACTIVE: u16 = 0x04;
    pub const LIFT_OFF: u16 = 0x0A;
    pub const DPI: u16 = 0x0C;
    pub const BUTTONS: u16 = 0x60;
    pub const DEBOUNCE: u16 = 0xA9;
    pub const MOTION_SYNC: u16 = 0xAB;
    pub const SLEEP: u16 = 0xAD;
    pub const ANGLE_SNAP: u16 = 0xAF;
    pub const RIPPLE: u16 = 0xB1;
    /// Whether the sensor uses the time below or one of its own, then that time.
    pub const SENSOR_SLEEP: u16 = 0xB5;
    pub const SENSOR_MODE: u16 = 0xB9;
    /// Seconds without movement until the radio goes quiet. ATK HUB does not show it.
    pub const RADIO_SLEEP: u16 = 0xBB;
    pub const ROTATION: u16 = 0xBD;
    pub const SHORTCUTS: u16 = 0x100;
    pub const DPI_WIDE: u16 = 0x1B00;
}

/// Bit of the `CHANGED` report for a switched profile. The others are DPI (1), polling (2),
/// lights (8, 16, 32) and battery (64).
pub const CHANGED_PROFILE: u8 = 4;

pub const POLLING: [(u8, u32); 7] = [
    (0x08, 125),
    (0x04, 250),
    (0x02, 500),
    (0x01, 1000),
    (0x10, 2000),
    (0x20, 4000),
    (0x40, 8000),
];
/// The radio time is one byte of seconds, so nothing beyond 255 is real.
pub const SLEEP_SECONDS: [u32; 6] = [10, 30, 60, 120, 180, 240];
pub const DEBOUNCE_MS: [u8; 7] = [0, 1, 2, 4, 8, 15, 20];
pub const MAX_STAGES: usize = 8;
pub const BUTTONS: usize = 6;

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

/// The byte that makes `bytes` plus itself add up to 0x55.
pub fn check(bytes: &[u8]) -> u8 {
    0x55u8.wrapping_sub(sum(bytes))
}

pub fn sealed(bytes: &[u8]) -> bool {
    sum(bytes) == 0x55
}

pub fn pair(value: u8) -> [u8; 2] {
    [value, check(&[value])]
}

/// The value of a checked pair, or `None` when it was never programmed.
pub fn unpair(bytes: &[u8]) -> Option<u8> {
    match bytes {
        [v, c, ..] if sealed(&[*v, *c]) => Some(*v),
        _ => None,
    }
}

/// `len` is separate from `data` because a read asks for bytes it does not send.
pub fn frame(cmd: u8, addr: u16, len: u8, data: &[u8]) -> [u8; FRAME] {
    debug_assert!(data.len() <= CHUNK && usize::from(len) <= CHUNK);
    let mut f = [0u8; FRAME];
    let [hi, lo] = addr.to_be_bytes();
    f[..6].copy_from_slice(&[REPORT_ID, cmd, 0, hi, lo, len]);
    f[6..6 + data.len()].copy_from_slice(data);
    f[16] = check(&f[..16]);
    f
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub cmd: u8,
    pub status: u8,
    pub addr: u16,
    pub len: u8,
    pub data: [u8; CHUNK],
}

pub fn parse(raw: &[u8]) -> Option<Reply> {
    if raw.len() < FRAME || raw[0] != REPORT_ID || !sealed(&raw[..FRAME]) {
        return None;
    }
    let mut data = [0; CHUNK];
    data.copy_from_slice(&raw[6..16]);
    Some(Reply {
        cmd: raw[1],
        status: raw[2],
        addr: u16::from_be_bytes([raw[3], raw[4]]),
        len: raw[5],
        data,
    })
}

// --- DPI -----------------------------------------------------------------

/// Where stage `i` lives and how many bytes it takes.
pub fn dpi_slot(codec: DpiCodec, i: usize) -> (u16, u8) {
    let i = i as u16;
    match codec {
        DpiCodec::Wide => (addr::DPI_WIDE + 6 * i, 6),
        _ => (addr::DPI + 4 * i, 4),
    }
}

fn wide_axis(dpi: u32) -> (u16, bool) {
    if dpi < 40_000 {
        ((dpi.max(1) - 1) as u16, false)
    } else {
        ((dpi / 2 - 1) as u16, true)
    }
}

/// (low byte, nibble) of one axis in the four-byte records.
fn narrow_axis(codec: DpiCodec, dpi: u32) -> (u8, u8) {
    let doubled = dpi > 30_000;
    let base = if doubled { dpi / 2 } else { dpi };
    let (code, high_range) = match codec {
        DpiCodec::Ultra if base > 10_000 => ((base - 10_050) / 50, true),
        DpiCodec::Ultra => (base / 10 - 1, false),
        _ => (base / 50 - 1, false),
    };
    let nibble = ((code >> 8) as u8 & 3) << 2 | u8::from(high_range) << 1 | u8::from(doubled);
    ((code & 0xFF) as u8, nibble)
}

fn from_narrow_axis(codec: DpiCodec, low: u8, nibble: u8) -> u32 {
    let code = u32::from(nibble >> 2 & 3) << 8 | u32::from(low);
    let base = match codec {
        DpiCodec::Ultra if nibble & 2 != 0 => 10_050 + code * 50,
        DpiCodec::Ultra => (code + 1) * 10,
        _ => (code + 1) * 50,
    };
    if nibble & 1 != 0 { base * 2 } else { base }
}

pub fn encode_dpi(codec: DpiCodec, x: u32, y: u32) -> Vec<u8> {
    let mut out = match codec {
        DpiCodec::Wide => {
            let ((xv, xd), (yv, yd)) = (wide_axis(x), wide_axis(y));
            let [x0, x1] = xv.to_le_bytes();
            let [y0, y1] = yv.to_le_bytes();
            vec![x0, x1, y0, y1, u8::from(xd) | u8::from(yd) << 4]
        }
        _ => {
            let ((xb, xn), (yb, yn)) = (narrow_axis(codec, x), narrow_axis(codec, y));
            vec![xb, yb, yn << 4 | xn]
        }
    };
    out.push(check(&out));
    out
}

pub fn decode_dpi(codec: DpiCodec, raw: &[u8]) -> Option<(u32, u32)> {
    if !sealed(raw) {
        return None;
    }
    match (codec, raw) {
        (DpiCodec::Wide, [x0, x1, y0, y1, flags, _]) => {
            let axis = |lo: u8, hi: u8, doubled: bool| {
                (u32::from(u16::from_le_bytes([lo, hi])) + 1) * if doubled { 2 } else { 1 }
            };
            Some((
                axis(*x0, *x1, flags & 1 != 0),
                axis(*y0, *y1, flags & 16 != 0),
            ))
        }
        (DpiCodec::Ultra | DpiCodec::Step50, [x, y, mode, _]) => Some((
            from_narrow_axis(codec, *x, mode & 0x0F),
            from_narrow_axis(codec, *y, mode >> 4),
        )),
        _ => None,
    }
}

/// Nearest DPI the sensor can store and this program offers.
pub fn snap_dpi(sensor: Sensor, dpi: u32) -> u32 {
    let (min, max) = sensor.range();
    let step = match sensor.codec() {
        Some(DpiCodec::Ultra | DpiCodec::Wide) if dpi <= 10_000 => 10,
        _ if dpi > 30_000 => 100,
        _ => 50,
    };
    ((dpi + step / 2) / step * step).clamp(min, max)
}

// --- Buttons ---------------------------------------------------------------

const DOWN: u8 = 0x80;
const UP: u8 = 0x40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// HID modifier bits, then a keyboard usage.
    Chord(u8, u8),
    /// Consumer-control usage.
    Media(u16),
}

impl Keys {
    /// The shortcut table entry: event count, three bytes per event, checksum.
    pub fn encode(self) -> Vec<u8> {
        let mut events: Vec<[u8; 3]> = Vec::new();
        match self {
            Keys::Chord(mods, key) => {
                if mods != 0 {
                    events.push([DOWN, mods, 0]);
                }
                events.push([DOWN | 1, key, 0]);
                events.push([UP | 1, key, 0]);
                if mods != 0 {
                    events.push([UP, mods, 0]);
                }
            }
            Keys::Media(usage) => {
                let [lo, hi] = usage.to_le_bytes();
                events.push([DOWN | 2, lo, hi]);
                events.push([UP | 2, lo, hi]);
            }
        }
        let mut out = vec![events.len() as u8];
        out.extend(events.concat());
        out.push(check(&out));
        out
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let count = usize::from(*raw.first()?);
        let end = 1 + count * 3;
        if !(2..=6).contains(&count) || raw.len() <= end || !sealed(&raw[..=end]) {
            return None;
        }
        let events: Vec<&[u8]> = raw[1..end].chunks(3).collect();
        let keys = match events.as_slice() {
            [d, _] if d[0] == DOWN | 2 => Keys::Media(u16::from_le_bytes([d[1], d[2]])),
            [d, _] if d[0] == DOWN | 1 => Keys::Chord(0, d[1]),
            [m, d, _, _] if m[0] == DOWN && d[0] == DOWN | 1 => Keys::Chord(m[1], d[1]),
            _ => return None,
        };
        // Anything this program would write differently is somebody else's macro.
        (keys.encode() == raw[..=end]).then_some(keys)
    }
}

const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const SUPER: u8 = 8;

#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub id: &'static str,
    pub record: [u8; 3],
    pub keys: Option<Keys>,
}

const fn act(id: &'static str, record: [u8; 3]) -> Action {
    Action {
        id,
        record,
        keys: None,
    }
}
const fn keys(id: &'static str, keys: Keys) -> Action {
    Action {
        id,
        record: [5, 0, 0],
        keys: Some(keys),
    }
}

/// Everything a button can be set to from here. The order is the order in the app.
pub const ACTIONS: &[Action] = &[
    act("left", [1, 1, 0]),
    act("right", [1, 2, 0]),
    act("middle", [1, 4, 0]),
    act("back", [1, 8, 0]),
    act("forward", [1, 16, 0]),
    act("dpi-cycle", [2, 1, 0]),
    act("dpi-up", [2, 2, 0]),
    act("dpi-down", [2, 3, 0]),
    act("polling-cycle", [7, 0, 0]),
    act("scroll-up", [11, 1, 0]),
    act("scroll-down", [11, 2, 0]),
    act("scroll-left", [3, 1, 0]),
    act("scroll-right", [3, 2, 0]),
    keys("play-pause", Keys::Media(0xCD)),
    keys("next-track", Keys::Media(0xB5)),
    keys("previous-track", Keys::Media(0xB6)),
    keys("volume-up", Keys::Media(0xE9)),
    keys("volume-down", Keys::Media(0xEA)),
    keys("mute", Keys::Media(0xE2)),
    keys("copy", Keys::Chord(CTRL, 0x06)),
    keys("cut", Keys::Chord(CTRL, 0x1B)),
    keys("paste", Keys::Chord(CTRL, 0x19)),
    keys("undo", Keys::Chord(CTRL, 0x1D)),
    keys("redo", Keys::Chord(CTRL | SHIFT, 0x1D)),
    keys("enter", Keys::Chord(0, 0x28)),
    keys("escape", Keys::Chord(0, 0x29)),
    keys("super-space", Keys::Chord(SUPER, 0x2C)),
    act("disabled", [0, 0, 0]),
];

pub const DEFAULT_BUTTONS: [&str; BUTTONS] =
    ["left", "right", "middle", "back", "forward", "dpi-cycle"];

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// Match a stored record; `shortcut` is only consulted for shortcut records.
pub fn identify(record: [u8; 3], shortcut: Option<Keys>) -> Option<&'static Action> {
    if record[0] == 5 {
        let k = shortcut?;
        return ACTIONS.iter().find(|a| a.keys == Some(k));
    }
    if record[0] == 0 {
        return action("disabled");
    }
    ACTIONS
        .iter()
        .find(|a| a.keys.is_none() && a.record == record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    // Bytes captured from an ATK A9 Ultimate + (1,53), firmware 5.20, behind 373b:1278.
    #[test]
    fn captured_frames() {
        assert_eq!(
            frame(cmd::IDENTITY, 0, 0, &[]).to_vec(),
            hex("08 10 00 00 00 00 00 00 00 00 00 00 00 00 00 00 3d")
        );
        assert_eq!(
            frame(cmd::READ, 0, 10, &[]).to_vec(),
            hex("08 08 00 00 00 0a 00 00 00 00 00 00 00 00 00 00 3b")
        );
        let b = parse(&hex("08 04 00 00 00 02 41 00 0f ad 00 00 00 00 00 00 4a")).unwrap();
        assert_eq!((b.cmd, b.len, b.data[0]), (cmd::BATTERY, 2, 65));
        assert_eq!(u16::from_be_bytes([b.data[2], b.data[3]]), 4013);
        assert_eq!(
            parse(&hex("08 04 00 00 00 02 41 00 0f ad 00 00 00 00 00 00 4b")),
            None
        );
        assert_eq!(parse(&[8, 4]), None);
    }

    #[test]
    fn captured_wide_dpi() {
        for (raw, dpi) in [
            ("8f 01 8f 01 00 35", 400),
            ("1f 03 1f 03 00 11", 800),
            ("3f 06 3f 06 00 cb", 1600),
            ("7f 0c 7f 0c 00 3f", 3200),
        ] {
            assert_eq!(decode_dpi(DpiCodec::Wide, &hex(raw)), Some((dpi, dpi)));
            assert_eq!(encode_dpi(DpiCodec::Wide, dpi, dpi), hex(raw));
        }
        assert_eq!(decode_dpi(DpiCodec::Wide, &hex("8f 01 8f 01 00 36")), None);
        assert_eq!(decode_dpi(DpiCodec::Wide, &hex("07 07 00 47")), None);
    }

    #[test]
    fn captured_narrow_dpi() {
        // Step 50 from an X1 Pro Max, Ultra from an A9 Ultimate.
        assert_eq!(
            decode_dpi(DpiCodec::Step50, &hex("17 17 00 27")),
            Some((1200, 1200))
        );
        assert_eq!(
            decode_dpi(DpiCodec::Ultra, &hex("9f 9f 00 17")),
            Some((1600, 1600))
        );
        assert_eq!(
            decode_dpi(DpiCodec::Ultra, &hex("3f 3f 44 93")),
            Some((3200, 3200))
        );
    }

    #[test]
    fn every_offered_dpi_survives_the_round_trip() {
        for m in crate::models::MODELS {
            let Some(codec) = m.sensor.codec() else {
                continue;
            };
            let (min, max) = m.sensor.range();
            let mut want = min;
            while want <= max {
                let dpi = snap_dpi(m.sensor, want);
                let raw = encode_dpi(codec, dpi, min);
                assert_eq!(
                    decode_dpi(codec, &raw),
                    Some((dpi, min)),
                    "{} {dpi}",
                    m.name
                );
                want += 10;
            }
        }
    }

    #[test]
    fn pairs() {
        assert_eq!(pair(6), [6, 0x4F]);
        assert_eq!(unpair(&[6, 0x4F]), Some(6));
        assert_eq!(unpair(&[0xFF, 0xFF]), None);
        assert_eq!(unpair(&pair(-5i8 as u8)), Some(251));
    }

    #[test]
    fn shortcuts() {
        for a in ACTIONS {
            if let Some(k) = a.keys {
                let raw = k.encode();
                assert!(sealed(&raw) && raw.len() <= 20);
                assert_eq!(Keys::decode(&raw), Some(k));
                assert_eq!(identify(a.record, Some(k)).unwrap().id, a.id);
            } else {
                assert_eq!(identify(a.record, None).unwrap().id, a.id);
            }
        }
        assert_eq!(Keys::decode(&hex("00 55")), None);
        assert_eq!(identify([5, 0, 0], None).map(|a| a.id), None);
        assert_eq!(identify([6, 0, 1], None).map(|a| a.id), None);
    }
}
