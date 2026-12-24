//! Reading and changing a mouse's settings. Every change is read back before it counts as done.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::hid::{Error, Hid, Link, Node, Result};
use crate::models::{self, Model};
use crate::proto::{self, Keys, addr, cmd, pair, unpair};

const REPLY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub millivolts: Option<u16>,
}

/// Fields are `None` when this mouse does not have the setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub model: String,
    pub cid: u8,
    pub mid: u8,
    pub sensor: String,
    pub firmware: String,
    pub receiver_firmware: Option<String>,
    pub wireless: bool,
    pub battery: Battery,
    pub polling: Option<u32>,
    pub max_polling: u32,
    /// DPI (x, y) of each stage; empty when this sensor's encoding is unknown.
    pub stages: Vec<(u32, u32)>,
    pub stage_count: usize,
    pub active_stage: usize,
    pub dpi_range: (u32, u32),
    /// Tenths of a millimetre.
    pub lift_off: Option<u8>,
    pub lift_off_choices: Vec<u8>,
    pub debounce: Option<u8>,
    pub motion_sync: Option<bool>,
    pub angle_snap: Option<bool>,
    pub ripple: Option<bool>,
    pub sleep: Option<u32>,
    pub sensor_mode: Option<u8>,
    pub rotation: Option<i8>,
    /// Action ids; "custom" for something set by another program.
    pub buttons: Vec<String>,
    pub profile: Option<u8>,
}

impl State {
    /// What this will look like after `change`, before the mouse has confirmed it.
    pub fn preview(&mut self, change: &Change) {
        match change {
            Change::Polling(hz) => self.polling = Some(*hz),
            Change::ActiveStage(i) => self.active_stage = *i,
            Change::Dpi(i, x, y) => {
                if let Some(s) = self.stages.get_mut(*i) {
                    *s = (*x, *y);
                }
            }
            Change::StageCount(n) => {
                let last = self.stages.last().copied().unwrap_or((800, 800));
                self.stages.resize(*n, last);
                self.stage_count = *n;
                self.active_stage = self.active_stage.min(n.saturating_sub(1));
            }
            Change::LiftOff(mm) => self.lift_off = Some(*mm),
            Change::Debounce(ms) => self.debounce = Some(*ms),
            Change::MotionSync(on) => self.motion_sync = Some(*on),
            Change::AngleSnap(on) => self.angle_snap = Some(*on),
            Change::Ripple(on) => self.ripple = Some(*on),
            Change::Sleep(s) => self.sleep = Some(*s),
            Change::SensorMode(m) => self.sensor_mode = Some(*m),
            Change::Rotation(deg) => self.rotation = Some(*deg),
            Change::Button(i, id) => {
                if let Some(b) = self.buttons.get_mut(*i) {
                    b.clone_from(id);
                }
            }
            Change::Profile(p) => self.profile = Some(*p),
        }
    }
}

pub struct Mouse<L: Link = Hid> {
    pub link: L,
    model: Option<&'static Model>,
    wireless: bool,
    max_polling: u32,
    path: PathBuf,
}

impl Mouse<Hid> {
    pub fn open(node: &Node) -> Result<Self> {
        let mut mouse = Self::new(Hid::open(node)?, node.is_receiver(), node.max_polling());
        mouse.path.clone_from(&node.path);
        Ok(mouse)
    }

    /// Whether another connection is the better one now: a mouse on its charging cable shows up
    /// as a device of its own, and its receiver then only says that the mouse is gone.
    pub fn superseded(&self) -> bool {
        crate::hid::discover()
            .first()
            .is_some_and(|n| n.path != self.path)
    }

    /// The first mouse that can be opened.
    pub fn find() -> Result<Self> {
        let nodes = crate::hid::discover();
        let mut last = Error::Missing;
        for node in &nodes {
            match Self::open(node) {
                Ok(m) => return Ok(m),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

impl<L: Link> Mouse<L> {
    pub fn new(link: L, wireless: bool, max_polling: u32) -> Self {
        Self {
            link,
            model: None,
            wireless,
            max_polling,
            path: PathBuf::new(),
        }
    }

    // --- Plain commands ---

    fn ask(&mut self, command: u8, tries: u32) -> Result<proto::Reply> {
        self.link
            .exchange(proto::frame(command, 0, 0, &[]), REPLY, tries)
    }

    /// Asks the receiver only, so this neither wakes the mouse nor keeps it awake.
    pub fn online(&mut self) -> Result<bool> {
        if !self.wireless {
            return Ok(true);
        }
        Ok(self.ask(cmd::ONLINE, 2)?.data[0] == 1)
    }

    pub fn battery(&mut self) -> Result<Battery> {
        let r = self.ask(cmd::BATTERY, 2)?;
        let mv = u16::from_be_bytes([r.data[2], r.data[3]]);
        Ok(Battery {
            percent: r.data[0].min(100),
            charging: r.data[1] == 1,
            millivolts: (2500..=5000).contains(&mv).then_some(mv),
        })
    }

    pub fn identify(&mut self) -> Result<(u8, u8)> {
        let r = self.ask(cmd::IDENTITY, 3)?;
        let id = (r.data[0], r.data[1]);
        if id == (0, 0) {
            return Err(Error::Asleep);
        }
        self.model = models::find(id.0, id.1);
        Ok(id)
    }

    fn version(&mut self, command: u8) -> Result<String> {
        let r = self.ask(command, 1)?;
        Ok(format!("{:x}.{:02x}", r.data[0], r.data[1]))
    }

    // --- Memory ---

    fn read<const N: usize>(&mut self, at: u16) -> Result<[u8; N]> {
        let r = self
            .link
            .exchange(proto::frame(cmd::READ, at, N as u8, &[]), REPLY, 3)?;
        let mut out = [0; N];
        out.copy_from_slice(&r.data[..N]);
        Ok(out)
    }

    fn read_vec(&mut self, at: u16, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let n = (len - out.len()).min(proto::CHUNK);
            let at = at + out.len() as u16;
            let r = self
                .link
                .exchange(proto::frame(cmd::READ, at, n as u8, &[]), REPLY, 3)?;
            out.extend_from_slice(&r.data[..n]);
        }
        Ok(out)
    }

    /// Write and read back. Writes only `bytes`, never the neighbouring settings.
    fn write(&mut self, at: u16, bytes: &[u8]) -> Result<()> {
        for (i, chunk) in bytes.chunks(proto::CHUNK).enumerate() {
            let at = at + (i * proto::CHUNK) as u16;
            let request = proto::frame(cmd::WRITE, at, chunk.len() as u8, chunk);
            self.link.exchange(request, REPLY, 3)?;
        }
        if self.read_vec(at, bytes.len())? == bytes {
            return Ok(());
        }
        // The first read can still see the old value.
        std::thread::sleep(Duration::from_millis(60));
        if self.read_vec(at, bytes.len())? == bytes {
            return Ok(());
        }
        Err(Error::NotKept)
    }

    /// Change a checked pair, but only where the mouse already has one.
    fn set_pair(&mut self, at: u16, value: u8) -> Result<()> {
        if unpair(&self.read::<2>(at)?).is_none() {
            return Err(Error::Rejected(
                "this mouse does not have that setting".into(),
            ));
        }
        self.write(at, &pair(value))
    }

    // --- Everything at once ---

    /// Battery, DPI and polling rate: what changes while the mouse is in use.
    pub fn read_live(&mut self, s: &mut State) -> Result<()> {
        s.battery = self.battery()?;
        let row = self.read::<10>(addr::POLLING)?;
        s.polling = unpair(&row).and_then(|c| {
            proto::POLLING
                .iter()
                .find(|(code, _)| *code == c)
                .map(|(_, hz)| *hz)
        });
        s.stage_count = unpair(&row[2..])
            .map_or(0, usize::from)
            .clamp(1, proto::MAX_STAGES);
        s.active_stage = unpair(&row[4..])
            .map_or(0, usize::from)
            .min(s.stage_count - 1);
        s.stages.clear();
        if let Some(codec) = self.model.and_then(|m| m.sensor.codec()) {
            for i in 0..s.stage_count {
                let (at, len) = proto::dpi_slot(codec, i);
                match proto::decode_dpi(codec, &self.read_vec(at, usize::from(len))?) {
                    Some(dpi) => s.stages.push(dpi),
                    None => {
                        s.stages.clear();
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn read_all(&mut self) -> Result<State> {
        let (cid, mid) = self.identify()?;
        let mut s = State {
            cid,
            mid,
            wireless: self.wireless,
            max_polling: self.max_polling,
            firmware: self.version(cmd::FIRMWARE).unwrap_or_default(),
            ..State::default()
        };
        if self.wireless {
            s.receiver_firmware = self.version(cmd::DONGLE_FIRMWARE).ok();
        }
        match self.model {
            Some(m) => {
                s.model = m.name.into();
                s.sensor = m.sensor.name().into();
                s.dpi_range = m.sensor.range();
                s.lift_off_choices = m.sensor.lift_off().iter().map(|(_, mm)| *mm).collect();
            }
            None => s.model = format!("ATK / VXE {cid},{mid}"),
        }
        self.read_live(&mut s)?;

        let lift = self.read::<2>(addr::LIFT_OFF)?;
        s.lift_off = self.model.and_then(|m| {
            let code = unpair(&lift)?;
            m.sensor
                .lift_off()
                .iter()
                .find(|(c, _)| *c == code)
                .map(|(_, mm)| *mm)
        });
        let adv = self.read::<10>(addr::DEBOUNCE)?;
        let flag = |i: usize| unpair(&adv[i..]).filter(|v| *v < 2).map(|v| v == 1);
        s.debounce = unpair(&adv);
        s.motion_sync = flag(2);
        s.sleep = match unpair(&self.read::<2>(addr::RADIO_SLEEP)?) {
            Some(seconds) => Some(u32::from(seconds)),
            None => unpair(&adv[4..]).map(|v| u32::from(v) * 10),
        };
        s.angle_snap = flag(6);
        s.ripple = flag(8);
        s.sensor_mode = unpair(&self.read::<2>(addr::SENSOR_MODE)?).filter(|m| *m < 4);
        let rot = self.read::<4>(addr::ROTATION)?;
        s.rotation = match (unpair(&rot), unpair(&rot[2..])) {
            (Some(_), Some(0)) => Some(0),
            (Some(a), Some(1)) => Some(a as i8).filter(|a| (-30..=30).contains(a)),
            _ => None,
        };
        let count = proto::BUTTONS - usize::from(self.model.is_some_and(|m| !m.bottom_button));
        for i in 0..count {
            let id = self.read_button(i)?;
            s.buttons.push(id);
        }
        s.profile = self
            .ask(cmd::GET_PROFILE, 2)
            .ok()
            .map(|r| r.data[0])
            .filter(|p| *p < 4);
        Ok(s)
    }

    fn read_button(&mut self, i: usize) -> Result<String> {
        let raw = self.read::<4>(addr::BUTTONS + 4 * i as u16)?;
        if !proto::sealed(&raw) {
            return Ok("custom".into());
        }
        let shortcut = if raw[0] == 5 {
            Keys::decode(&self.read_vec(addr::SHORTCUTS + 32 * i as u16, 20)?)
        } else {
            None
        };
        let known = proto::identify([raw[0], raw[1], raw[2]], shortcut);
        Ok(known.map_or("custom", |a| a.id).into())
    }

    // --- Changes ---

    fn known(&mut self) -> Result<&'static Model> {
        if self.model.is_none() {
            self.identify()?;
        }
        self.model.ok_or_else(|| {
            Error::Rejected(
                "this model is not in the catalogue, so its settings stay read-only".into(),
            )
        })
    }

    pub fn apply(&mut self, change: &Change) -> Result<()> {
        let model = self.known()?;
        let bad = |what: &str| Err(Error::Rejected(what.into()));
        match change {
            Change::Polling(hz) => {
                let code = proto::POLLING
                    .iter()
                    .find(|(_, h)| h == hz && *hz <= self.max_polling);
                match code {
                    Some((code, _)) => self.set_pair(addr::POLLING, *code),
                    None => bad("polling rate not available on this link"),
                }
            }
            Change::ActiveStage(i) => {
                let count = unpair(&self.read::<2>(addr::STAGE_COUNT)?).unwrap_or(1);
                if *i >= usize::from(count) {
                    return bad("no such DPI stage");
                }
                self.set_pair(addr::STAGE_ACTIVE, *i as u8)
            }
            Change::Dpi(i, x, y) => {
                let Some(codec) = model.sensor.codec() else {
                    return bad("DPI of this sensor cannot be changed yet");
                };
                let (min, max) = model.sensor.range();
                if *i >= proto::MAX_STAGES || [x, y].iter().any(|d| **d < min || **d > max) {
                    return bad("DPI out of range");
                }
                let (at, len) = proto::dpi_slot(codec, *i);
                // A table that does not decode is not the table this codec thinks it is.
                if proto::decode_dpi(codec, &self.read_vec(at, usize::from(len))?).is_none() {
                    return bad("the DPI table does not look as expected; nothing was changed");
                }
                let (x, y) = (
                    proto::snap_dpi(model.sensor, *x),
                    proto::snap_dpi(model.sensor, *y),
                );
                self.write(at, &proto::encode_dpi(codec, x, y))
            }
            Change::StageCount(n) => {
                if !(1..=proto::MAX_STAGES).contains(n) {
                    return bad("between 1 and 8 DPI stages");
                }
                let row = self.read::<4>(addr::STAGE_COUNT)?;
                let (Some(_), Some(active)) = (unpair(&row), unpair(&row[2..])) else {
                    return bad("this mouse does not have that setting");
                };
                // Both in one write, so the active stage never points past the end.
                let [a, b] = pair(*n as u8);
                let [c, d] = pair(active.min(*n as u8 - 1));
                self.write(addr::STAGE_COUNT, &[a, b, c, d])
            }
            Change::LiftOff(mm) => match model.sensor.lift_off().iter().find(|(_, m)| m == mm) {
                Some((code, _)) => self.set_pair(addr::LIFT_OFF, *code),
                None => bad("lift-off height not available"),
            },
            Change::Debounce(ms) if proto::DEBOUNCE_MS.contains(ms) => {
                self.set_pair(addr::DEBOUNCE, *ms)
            }
            Change::Debounce(_) => bad("debounce must be 0, 1, 2, 4, 8, 15 or 20 ms"),
            Change::MotionSync(on) => self.set_pair(addr::MOTION_SYNC, u8::from(*on)),
            Change::AngleSnap(on) => self.set_pair(addr::ANGLE_SNAP, u8::from(*on)),
            Change::Ripple(on) => self.set_pair(addr::RIPPLE, u8::from(*on)),
            Change::Sleep(s) if proto::SLEEP_SECONDS.contains(s) => {
                let tens = (s / 10) as u8;
                self.set_pair(addr::SLEEP, tens)?;
                // The radio has its own time too, 10 s from the factory, which is when the mouse
                // really drops off.
                if unpair(&self.read::<2>(addr::RADIO_SLEEP)?).is_some() {
                    let seconds = u8::try_from(*s).unwrap_or(u8::MAX);
                    self.write(addr::RADIO_SLEEP, &pair(seconds))?;
                }
                // The sensor has a sleep timer of its own. Unless it is switched to this time,
                // the pointer stops sooner than the mouse sleeps.
                let raw = self.read::<4>(addr::SENSOR_SLEEP)?;
                if unpair(&raw).is_none() || unpair(&raw[2..]).is_none() {
                    return Ok(());
                }
                let ([a, b], [c, d]) = (pair(1), pair(tens));
                self.write(addr::SENSOR_SLEEP, &[a, b, c, d])
            }
            Change::Sleep(_) => bad("sleep must be 10, 30, 60, 120, 180 or 240 s"),
            Change::SensorMode(m) if *m < 3 => self.set_pair(addr::SENSOR_MODE, *m),
            Change::SensorMode(_) => bad("no such sensor mode"),
            Change::Rotation(deg) if (-30..=30).contains(deg) => {
                let raw = self.read::<4>(addr::ROTATION)?;
                if unpair(&raw).is_none() || unpair(&raw[2..]).is_none() {
                    return bad("this mouse does not have that setting");
                }
                let [a, b] = pair(*deg as u8);
                let [c, d] = pair(u8::from(*deg != 0));
                self.write(addr::ROTATION, &[a, b, c, d])
            }
            Change::Rotation(_) => bad("rotation must be between -30 and 30 degrees"),
            Change::Button(i, id) => self.set_button(model, *i, id),
            Change::Profile(p) if *p < 4 => {
                self.link
                    .exchange(proto::frame(cmd::SET_PROFILE, 0, 1, &[*p]), REPLY, 3)?;
                std::thread::sleep(Duration::from_millis(150));
                match self.ask(cmd::GET_PROFILE, 3)?.data[0] == *p {
                    true => Ok(()),
                    false => bad("the mouse stayed on its profile"),
                }
            }
            Change::Profile(_) => bad("no such profile"),
        }
    }

    fn set_button(&mut self, model: &Model, i: usize, id: &str) -> Result<()> {
        if i >= proto::BUTTONS || (i == 5 && !model.bottom_button) {
            return Err(Error::Rejected("no such button".into()));
        }
        let action =
            proto::action(id).ok_or_else(|| Error::Rejected(format!("unknown action {id}")))?;
        if id != "left" {
            let mut left_elsewhere = false;
            for other in (0..proto::BUTTONS - usize::from(!model.bottom_button)).filter(|o| *o != i)
            {
                left_elsewhere |= self.read_button(other)? == "left";
            }
            if !left_elsewhere {
                return Err(Error::NoLeftClick);
            }
        }
        // The keys first: the button must never point at an old shortcut.
        if let Some(keys) = action.keys {
            self.write(addr::SHORTCUTS + 32 * i as u16, &keys.encode())?;
        }
        let mut record = action.record.to_vec();
        record.push(proto::check(&record));
        self.write(addr::BUTTONS + 4 * i as u16, &record)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Polling(u32),
    ActiveStage(usize),
    Dpi(usize, u32, u32),
    StageCount(usize),
    LiftOff(u8),
    Debounce(u8),
    MotionSync(bool),
    AngleSnap(bool),
    Ripple(bool),
    Sleep(u32),
    SensorMode(u8),
    Rotation(i8),
    Button(usize, String),
    Profile(u8),
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::proto::{FRAME, Reply, parse};

    /// Memory of a real A9 Ultimate +, answering like the real one.
    pub struct Fake {
        pub mem: Vec<u8>,
        pub writes: Vec<(u16, Vec<u8>)>,
        pub asleep: bool,
        pub stubborn: bool,
        profile: u8,
        id: (u8, u8),
    }

    pub const LOW: &str = "
        01 54 04 51 02 53 00 55 00 55 06 4f 07 07 00 47 0f 0f 00 37 1f 1f 00 17 3f 3f 00 d7 3f 3f 00 d7
        3f 3f 00 d7 3f 3f 00 d7 3f 3f 00 d7 ff 00 00 56 00 ff 00 56 00 00 ff 56 ff 00 ff 57 ff 00 ff 57
        ff 00 ff 57 ff 00 ff 57 ff 00 ff 57 02 53 80 d5 03 52 00 55 ff 00 ff 57 00 55 80 d5 03 52 00 55
        01 01 00 53 01 02 00 52 01 04 00 50 01 08 00 4c 01 10 00 44 02 01 00 52 09 00 00 4c 02 03 00 50
        07 00 00 4e 08 04 00 49 04 0a 03 44 00 00 00 55 00 00 00 55 00 00 00 55 00 00 00 55 00 00 00 55
        01 ff 00 ff 08 08 46 00 55 01 54 01 54 06 4f 00 55 00 55 00 55 00 55 06 4f 00 55 0a 4b 00 55 00
        55 00 55 00 00 80 3f 96";
    pub const WIDE: &str = "
        8f 01 8f 01 00 35 1f 03 1f 03 00 11 3f 06 3f 06 00 cb 7f 0c 7f 0c 00 3f 7f 0c 7f 0c 00 3f
        7f 0c 7f 0c 00 3f 7f 0c 7f 0c 00 3f 7f 0c 7f 0c 00 3f";

    impl Fake {
        pub fn new() -> Self {
            let hex = |s: &str| -> Vec<u8> {
                s.split_whitespace()
                    .map(|b| u8::from_str_radix(b, 16).unwrap())
                    .collect()
            };
            let mut mem = vec![0xFF; 0x1C00];
            let low = hex(LOW);
            mem[..low.len()].copy_from_slice(&low);
            let wide = hex(WIDE);
            mem[0x1B00..0x1B00 + wide.len()].copy_from_slice(&wide);
            Self {
                mem,
                writes: vec![],
                asleep: false,
                stubborn: false,
                profile: 0,
                id: (1, 53),
            }
        }
    }

    impl Link for Fake {
        fn exchange(&mut self, req: [u8; FRAME], _: Duration, _: u32) -> Result<Reply> {
            let mut r = parse(&req).expect("requests are well formed");
            let (at, n) = (usize::from(r.addr), usize::from(r.len));
            if self.asleep && r.cmd != cmd::ONLINE {
                return Err(Error::Asleep);
            }
            match r.cmd {
                cmd::ONLINE => r.data[0] = u8::from(!self.asleep),
                cmd::BATTERY => r.data[..4].copy_from_slice(&[65, 0, 0x0F, 0xAD]),
                cmd::IDENTITY => r.data[..2].copy_from_slice(&[self.id.0, self.id.1]),
                cmd::FIRMWARE => r.data[..2].copy_from_slice(&[0x05, 0x20]),
                cmd::DONGLE_FIRMWARE => r.data[..2].copy_from_slice(&[0x05, 0x01]),
                cmd::GET_PROFILE => r.data[0] = self.profile,
                cmd::SET_PROFILE => self.profile = r.data[0],
                cmd::READ => r.data[..n].copy_from_slice(&self.mem[at..at + n]),
                cmd::WRITE => {
                    self.writes.push((r.addr, r.data[..n].to_vec()));
                    if !self.stubborn {
                        self.mem[at..at + n].copy_from_slice(&r.data[..n]);
                    }
                }
                c => panic!("unexpected command {c:#x}"),
            }
            Ok(r)
        }
    }

    fn mouse() -> Mouse<Fake> {
        Mouse::new(Fake::new(), true, 8000)
    }

    #[test]
    fn reads_the_real_mouse() {
        let s = mouse().read_all().unwrap();
        assert_eq!(s.model, "ATK A9 Ultimate +");
        assert_eq!(s.sensor, "PAW3955 Master");
        assert_eq!(
            (s.firmware.as_str(), s.receiver_firmware.as_deref()),
            ("5.20", Some("5.01"))
        );
        assert_eq!(
            s.battery,
            Battery {
                percent: 65,
                charging: false,
                millivolts: Some(4013)
            }
        );
        assert_eq!(s.polling, Some(1000));
        assert_eq!(
            s.stages,
            [(400, 400), (800, 800), (1600, 1600), (3200, 3200)]
        );
        assert_eq!((s.stage_count, s.active_stage), (4, 2));
        assert_eq!(
            (s.lift_off, s.debounce, s.sleep),
            (Some(12), Some(1), Some(10))
        );
        assert_eq!(
            (s.motion_sync, s.angle_snap, s.ripple),
            (Some(true), Some(false), Some(false))
        );
        assert_eq!(
            (s.sensor_mode, s.rotation, s.profile),
            (Some(0), Some(0), Some(0))
        );
        assert_eq!(s.buttons, proto::DEFAULT_BUTTONS);
    }

    #[test]
    fn changes_touch_only_their_own_bytes() {
        type Writes = Vec<(u16, Vec<u8>)>;
        let cases: Vec<(Change, Writes)> = vec![
            (Change::Polling(4000), vec![(0x00, vec![0x20, 0x35])]),
            (Change::ActiveStage(1), vec![(0x04, vec![1, 0x54])]),
            (
                Change::Dpi(2, 1650, 1650),
                vec![(0x1B0C, vec![0x71, 0x06, 0x71, 0x06, 0, 0x67])],
            ),
            (Change::StageCount(2), vec![(0x02, vec![2, 0x53, 1, 0x54])]),
            (Change::StageCount(5), vec![(0x02, vec![5, 0x50, 2, 0x53])]),
            (Change::LiftOff(7), vec![(0x0A, vec![1, 0x54])]),
            (
                Change::Sleep(120),
                vec![
                    (0xAD, vec![12, 0x49]),
                    (0xBB, vec![120, 0xDD]),
                    (0xB5, vec![1, 0x54, 12, 0x49]),
                ],
            ),
            (Change::SensorMode(1), vec![(0xB9, vec![1, 0x54])]),
            (
                Change::Rotation(-5),
                vec![(0xBD, vec![0xFB, 0x5A, 1, 0x54])],
            ),
            (
                Change::Button(3, "middle".into()),
                vec![(0x6C, vec![1, 4, 0, 0x50])],
            ),
            (
                Change::Button(4, "play-pause".into()),
                vec![
                    (0x180, vec![2, 0x82, 0xCD, 0, 0x42, 0xCD, 0, 0xF5]),
                    (0x70, vec![5, 0, 0, 0x50]),
                ],
            ),
        ];
        for (change, writes) in cases {
            let mut m = mouse();
            m.apply(&change)
                .unwrap_or_else(|e| panic!("{change:?}: {e}"));
            assert_eq!(m.link.writes, writes, "{change:?}");
        }
    }

    #[test]
    fn long_shortcuts_span_two_writes_and_read_back() {
        let mut m = mouse();
        m.apply(&Change::Button(4, "redo".into())).unwrap();
        assert_eq!(m.link.writes.len(), 3);
        assert_eq!(m.read_all().unwrap().buttons[4], "redo");
    }

    #[test]
    fn refuses_what_it_should() {
        let refused = [
            Change::Polling(1234),
            Change::ActiveStage(4),
            Change::Dpi(0, 60_000, 800),
            Change::StageCount(0),
            Change::LiftOff(20),
            Change::Debounce(3),
            Change::Sleep(45),
            Change::SensorMode(9),
            Change::Rotation(40),
            Change::Button(0, "right".into()),
            Change::Button(6, "left".into()),
            Change::Button(1, "nonsense".into()),
            Change::Profile(4),
        ];
        for change in refused {
            let mut m = mouse();
            let r = m.apply(&change);
            assert!(
                matches!(r, Err(Error::Rejected(_) | Error::NoLeftClick)),
                "{change:?}"
            );
            assert!(m.link.writes.is_empty(), "{change:?}");
        }
        // 1K link.
        let mut m = Mouse::new(Fake::new(), true, 1000);
        assert!(m.apply(&Change::Polling(8000)).is_err());
    }

    #[test]
    fn left_click_can_move_once_it_exists_elsewhere() {
        let mut m = mouse();
        m.apply(&Change::Button(1, "left".into())).unwrap();
        m.apply(&Change::Button(0, "right".into())).unwrap();
        assert!(m.apply(&Change::Button(1, "middle".into())).is_err());
    }

    #[test]
    fn unknown_models_are_read_only() {
        let mut m = mouse();
        m.link.id = (1, 250);
        let s = m.read_all().unwrap();
        assert_eq!(
            (s.model.as_str(), s.battery.percent),
            ("ATK / VXE 1,250", 65)
        );
        assert!(s.stages.is_empty());
        assert!(m.apply(&Change::Polling(500)).is_err());
        assert!(m.link.writes.is_empty());
    }

    #[test]
    fn a_value_that_does_not_stick_is_an_error() {
        let mut m = mouse();
        m.link.stubborn = true;
        assert!(matches!(
            m.apply(&Change::Polling(500)),
            Err(Error::NotKept)
        ));
    }

    #[test]
    fn asleep() {
        let mut m = mouse();
        m.link.asleep = true;
        assert!(!m.online().unwrap());
        assert!(matches!(m.read_all(), Err(Error::Asleep)));
        assert!(matches!(m.apply(&Change::Polling(500)), Err(Error::Asleep)));
    }
}
