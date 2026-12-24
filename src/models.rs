//! Mice that speak the 16-byte Compx protocol, by the (CID, MID) pair the mouse reports.
//! Names and sensors follow ATK HUB 3.2.37, by way of atk-control's catalogue (see NOTICE).

use Sensor::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Paw3955,
    Paw3950Ultra,
    Paw3950Dm,
    Paw3950,
    Paw3395Ultra,
    Paw3395,
    Paw3395Se,
    Paw3315,
    Paw3311,
    Core26k,
}

/// How a sensor's DPI stages are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpiCodec {
    /// 16 bits per axis in a table of its own at 0x1B00.
    Wide,
    /// 10 DPI steps, then 50 above 10,000.
    Ultra,
    /// 50 DPI steps.
    Step50,
}

impl Sensor {
    pub fn name(self) -> &'static str {
        match self {
            Paw3955 => "PAW3955 Master",
            Paw3950Ultra => "PAW3950 Ultra",
            Paw3950Dm => "PAW3950DM",
            Paw3950 => "PAW3950",
            Paw3395Ultra => "PAW3395 Ultra",
            Paw3395 => "PAW3395",
            Paw3395Se => "PAW3395SE",
            Paw3315 => "PAW3315",
            Paw3311 => "PAW3311",
            Core26k => "Core 26K",
        }
    }

    /// `None` when the encoding is a vendor lookup table that is not decoded here.
    pub fn codec(self) -> Option<DpiCodec> {
        match self {
            Paw3955 => Some(DpiCodec::Wide),
            Paw3950Ultra => Some(DpiCodec::Ultra),
            Paw3950Dm | Paw3950 | Paw3395Ultra | Paw3395 | Paw3395Se => Some(DpiCodec::Step50),
            Paw3315 | Paw3311 | Core26k => None,
        }
    }

    /// Lowest and highest DPI.
    pub fn range(self) -> (u32, u32) {
        match self {
            Paw3955 => (50, 50_000),
            Paw3950Ultra => (10, 42_000),
            Paw3950Dm | Paw3950 => (50, 36_000),
            Paw3395Ultra | Paw3395 => (100, 30_000),
            Paw3395Se => (200, 18_000),
            Paw3315 => (200, 16_000),
            Paw3311 => (200, 15_000),
            Core26k => (50, 26_000),
        }
    }

    /// Lift-off heights as (register code, tenths of a millimetre), lowest first.
    pub fn lift_off(self) -> &'static [(u8, u8)] {
        match self {
            Paw3955 | Paw3950Ultra => &[
                (1, 7),
                (2, 8),
                (3, 9),
                (4, 10),
                (5, 11),
                (6, 12),
                (7, 13),
                (8, 14),
                (9, 15),
                (10, 16),
                (11, 17),
            ],
            Paw3950 | Paw3950Dm => &[(3, 7), (1, 10), (2, 20)],
            _ => &[(1, 10), (2, 20)],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub cid: u8,
    pub mid: u8,
    pub name: &'static str,
    pub sensor: Sensor,
    pub bottom_button: bool,
}

pub fn find(cid: u8, mid: u8) -> Option<&'static Model> {
    MODELS.iter().find(|m| (m.cid, m.mid) == (cid, mid))
}

const fn m(cid: u8, mid: u8, name: &'static str, sensor: Sensor, bottom_button: bool) -> Model {
    Model {
        cid,
        mid,
        name,
        sensor,
        bottom_button,
    }
}

#[rustfmt::skip]
pub const MODELS: &[Model] = &[
    m(1, 2, "ATK Duckbill Ultra", Paw3950Ultra, true),
    m(1, 3, "ATK A9 Ultimate", Paw3950Ultra, true),
    m(1, 4, "ATK ZERO EX", Paw3950Ultra, false),
    m(1, 5, "ATK Y9 Ultimate", Paw3950Ultra, true),
    m(1, 6, "ATK A9 ULTRA MAX 2.0", Paw3395Ultra, true),
    m(1, 7, "ATK F1 EXTREME 2.0", Paw3950Ultra, false),
    m(1, 8, "ATK F1 Ultimate 2.0", Paw3950Ultra, false),
    m(1, 9, "ATK X1 EXTREME 2.0", Paw3950Ultra, false),
    m(1, 10, "ATK X1 Ultimate 2.0", Paw3950Ultra, false),
    m(1, 11, "ATK X1 Ultra Max 2.0", Paw3395Ultra, true),
    m(1, 12, "ATK F1 Ultra Max 2.0", Paw3395Ultra, true),
    m(1, 13, "ATK F1 LEVIATAN 2.0", Paw3950Ultra, false),
    m(1, 15, "ATK A9 Ultra Max 2.0 Tri-Mode", Paw3395Ultra, true),
    m(1, 16, "ATK U2 Ultimate 2.0", Paw3950Ultra, true),
    m(1, 17, "ATK U2 Mini 2.0", Paw3950Ultra, true),
    m(1, 18, "ATK U2 Ultra Max 2.0", Paw3395Ultra, true),
    m(1, 19, "ATK Z1 Ultimate 2.0", Paw3950Ultra, true),
    m(1, 20, "VXE R1 Ultra", Paw3395Ultra, true),
    m(1, 21, "ATK A9 Air", Paw3950Ultra, true),
    m(1, 22, "ATK X1 EXTREME GT", Paw3950Ultra, false),
    m(1, 23, "ATK Ghost EXTREME", Paw3950Ultra, true),
    m(1, 24, "ATK Ghost Ultimate", Paw3950Ultra, true),
    m(1, 25, "ATK Duckbill EXTREME", Paw3950Ultra, true),
    m(1, 26, "ATK ZERO", Paw3950Ultra, false),
    m(1, 27, "ATK A9 Mini", Paw3950Ultra, true),
    m(1, 28, "ATK A9 Mini", Paw3950Ultra, true),
    m(1, 30, "ATK PHANTOM EXTREME", Paw3955, false),
    m(1, 31, "ATK A9 Mini +", Paw3955, true),
    m(1, 32, "ATK X1 Ultra Max 2.0", Paw3950Ultra, true),
    m(1, 33, "ATK F1 Ultra Max 2.0", Paw3950Ultra, true),
    m(1, 37, "ATK A9 Ultra Max 2.0 Tri-Mode", Paw3950Ultra, true),
    m(1, 38, "ATK A9 ULTRA MAX 2.0", Paw3950Ultra, true),
    m(1, 39, "ATK A9 Ultimate +", Paw3955, true),
    m(1, 40, "ATK A9 Air +", Paw3955, true),
    m(1, 42, "ATK X1 Air +", Paw3955, false),
    m(1, 45, "ATK X1 EXTREME 2.0 +", Paw3955, false),
    m(1, 46, "ATK X1 Ultimate 2.0 +", Paw3955, false),
    m(1, 47, "ATK ZERO EX +", Paw3955, false),
    m(1, 48, "ATK Ghost EXTREME +", Paw3955, true),
    m(1, 49, "ATK Ghost Ultimate +", Paw3955, true),
    m(1, 50, "ATK U2 Ultimate 2.0 +", Paw3955, true),
    m(1, 51, "ATK U2 Mini 2.0 +", Paw3955, true),
    m(1, 52, "ATK A9 Mini +", Paw3955, true),
    m(1, 53, "ATK A9 Ultimate +", Paw3955, true),
    m(1, 54, "ATK A9 Air +", Paw3955, true),
    m(1, 55, "ATK PHANTOM ULTIMATE", Paw3955, false),
    m(1, 58, "ATK F1 V3 EXTREME +", Paw3955, false),
    m(1, 59, "ATK F1 Ultimate 2.0 +", Paw3955, false),
    m(1, 60, "ATK F1 V3 LEVIATAN +", Paw3955, false),
    m(1, 61, "ATK X1 Air +", Paw3955, false),
    m(1, 62, "ATK F1 V3 ULTIMATE +", Paw3955, false),
    m(1, 63, "ATK F1 V3 ULTIMATE +", Paw3955, false),
    m(1, 64, "ATK F1 V3 ULTIMATE +", Paw3955, false),
    m(1, 66, "ATK Y9 Ultimate +", Paw3955, true),
    m(1, 67, "ATK Z1 Ultimate 2.0 +", Paw3955, true),
    m(1, 71, "ATK A9 Wireless Charging", Paw3955, true),
    m(1, 75, "ATK A9 Ultimate Silent", Paw3955, true),
    m(1, 76, "ATK X1 Ultimate 2.0 Silent", Paw3955, false),
    m(1, 80, "ATK ARC 01 ULTIMATE+", Paw3955, true),
    m(1, 85, "ATK F1 V3 ULTIMATE", Paw3950Ultra, false),
    m(1, 87, "ATK X1 Ultra Max 2.0", Paw3950Dm, true),
    m(1, 90, "ATK F1 V3 PIKACHU Edition", Paw3955, false),
    m(1, 91, "ATK A9 Mini SPRIGATITO Edition", Paw3955, true),
    m(2, 1, "ATK Dragonfly F1 PRO", Paw3395, true),
    m(2, 2, "ATK Dragonfly F1 PRO", Paw3395, true),
    m(2, 3, "ATK Dragonfly F1 PRO MAX", Paw3395, true),
    m(2, 4, "ATK Dragonfly F1 PRO MAX", Paw3395, true),
    m(2, 5, "ATK Dragonfly F1 MOBA", Paw3395, true),
    m(2, 6, "ATK Dragonfly F1 MOBA", Paw3395, true),
    m(2, 7, "VXE R1 PRO", Paw3395, true),
    m(2, 8, "VXE R1 PRO", Paw3395, true),
    m(2, 11, "VXE R1", Paw3395, true),
    m(2, 12, "VXE R1", Paw3395, true),
    m(2, 19, "ATK Dragonfly F1S", Paw3395, true),
    m(2, 20, "ATK Dragonfly F1S", Paw3395, true),
    m(2, 27, "VXE R1 PRO MAX", Paw3395, true),
    m(2, 28, "VXE R1 PRO MAX", Paw3395, true),
    m(2, 29, "VXE R1SE", Paw3395Se, true),
    m(2, 30, "VXE R1SE", Paw3395Se, true),
    m(2, 31, "VXE R1SE+", Paw3395Se, true),
    m(2, 32, "VXE R1SE+", Paw3395Se, true),
    m(2, 33, "ATK Dragonfly F1 MOBA", Paw3395, true),
    m(2, 34, "VXE R1 PRO MAX", Paw3395, true),
    m(2, 36, "ATK F1 PRO", Paw3950, true),
    m(2, 37, "ATK F1 PRO MAX", Paw3950, true),
    m(2, 38, "ATK X1 PRO", Paw3950, true),
    m(2, 39, "ATK X1 PRO MAX", Paw3950, true),
    m(2, 40, "ATK Z1 PRO", Paw3950, true),
    m(2, 41, "ATK Z1 PRO MAX", Paw3950, true),
    m(2, 42, "ATK F1 Ultimate", Paw3950Ultra, false),
    m(2, 43, "ATK X1 Ultra", Paw3950Ultra, true),
    m(2, 44, "ATK FIERCE X", Paw3950Ultra, true),
    m(2, 45, "ATK F1 Ultra", Paw3950Ultra, false),
    m(2, 46, "ATK X1 Ultimate", Paw3950Ultra, false),
    m(2, 47, "MAD R MAJOR", Paw3950, false),
    m(2, 48, "ATK Dragonfly F1 PRO MAX Elden", Paw3395, true),
    m(2, 49, "MAD R", Paw3395, false),
    m(2, 50, "ATK F1 EXTREME", Paw3950Ultra, false),
    m(2, 52, "ATK Dragonfly F1 PRO MAX JOJO", Paw3395, true),
    m(2, 53, "ATK Z1 Ultra", Paw3950Ultra, true),
    m(2, 54, "MAD R +", Paw3395, false),
    m(2, 55, "MAD R MAJOR+", Paw3950, false),
    m(2, 56, "ATK F1 LEVIATAN", Paw3950Ultra, false),
    m(2, 57, "VXE R1 NK", Paw3395Se, true),
    m(2, 63, "VXE R1S+", Paw3311, true),
    m(2, 64, "ATK U2 MINI", Paw3950, true),
    m(2, 65, "ATK U2 Ultimate", Paw3950Ultra, true),
    m(2, 66, "ATK U2 Ultra", Paw3950, true),
    m(2, 67, "VXE R1 NK", Paw3395Se, true),
    m(2, 70, "ATK X1 EXTREME", Paw3950Ultra, true),
    m(2, 72, "VXE V3 NK", Paw3311, true),
    m(2, 73, "VXE V3 PRO NK", Paw3395Se, true),
    m(2, 76, "ATK X1 S NK", Paw3395, true),
    m(2, 77, "ATK X1 SE NK", Paw3395Se, true),
    m(2, 78, "ATK U2 Plus NK", Paw3395, true),
    m(2, 79, "ATK U2 NK", Paw3395Se, true),
    m(2, 83, "ATK A9 Plus NK", Paw3395, true),
    m(2, 84, "ATK A9 NK", Paw3395Se, true),
    m(2, 85, "ATK A9 Pro Max", Paw3395Ultra, true),
    m(2, 87, "ATK A9 Ultra", Paw3950Ultra, true),
    m(2, 88, "ATK A9 SE NK", Paw3311, true),
    m(2, 89, "ATK X1 Lite", Paw3395, true),
    m(2, 90, "ATK X1E", Paw3395Se, true),
    m(2, 92, "ATK U2 SE NK", Paw3311, true),
    m(2, 93, "DRAGONFLY F1 V2 Plus NK", Paw3395, true),
    m(2, 94, "DRAGONFLY F1 V2 NK", Paw3395Se, true),
    m(2, 95, "DRAGONFLY F1 V2 SE NK", Paw3311, true),
    m(2, 96, "ATK Y9 Plus NK", Paw3395, true),
    m(2, 97, "ATK Y9 NK", Paw3395Se, true),
    m(2, 98, "ATK Y9 SE NK", Paw3311, true),
    m(2, 99, "ATK A9", Paw3395Se, true),
    m(2, 100, "ATK U2 Pro Max", Paw3395Ultra, true),
    m(2, 104, "ATK Dragonfly F1 PRO", Paw3395, true),
    m(2, 105, "ATK Dragonfly F1 PRO MAX", Paw3395, true),
    m(2, 106, "ATK Dragonfly F1 MOBA", Paw3395, true),
    m(2, 107, "ATK A9 X", Paw3395Se, true),
    m(2, 108, "ATK Y9 PRO MAX", Paw3950, true),
    m(2, 109, "ATK U2", Paw3395Se, true),
    m(2, 110, "DRAGONFLY F1 V2 PRO MAX", Paw3395Ultra, true),
    m(2, 114, "VXE R1 UlTRA", Paw3395, true),
    m(2, 115, "ATK A9 NB ULTRA", Paw3950Ultra, true),
    m(2, 116, "VXE R1SE+", Paw3395Se, true),
    m(2, 117, "VXE R1 S NK", Paw3311, true),
    m(2, 120, "ATK A9 NB", Paw3395Se, true),
    m(2, 121, "VXE X3", Paw3315, true),
    m(2, 122, "VXE X3 Pro", Paw3395Se, true),
    m(2, 123, "VXE X3 Turbo", Paw3395Se, true),
    m(2, 124, "ATK U2 Plus NK", Paw3950Ultra, true),
    m(2, 125, "VXE R1 PRO", Paw3950Ultra, true),
    m(2, 126, "VXE R1 PRO MAX", Paw3950Ultra, true),
    m(2, 127, "VXE R1", Paw3950Ultra, true),
    m(2, 128, "ATK U2 Pro Max", Paw3950Ultra, true),
    m(2, 129, "ATK A9 NB ULTRA +", Paw3955, true),
    m(2, 130, "VXE R1SE+ Silent", Paw3395Se, true),
    m(2, 131, "Flow 7", Paw3950Ultra, true),
    m(2, 132, "ATK X1 S NK", Paw3950Ultra, true),
    m(2, 133, "MAD R+", Paw3950Ultra, false),
    m(2, 134, "ATK A9 MAG", Paw3955, true),
    m(2, 135, "ATK X1 MAG", Paw3955, true),
    m(2, 136, "VXE R1SE+", Core26k, true),
    m(2, 137, "VXE R1SE+ Silent", Core26k, true),
];
