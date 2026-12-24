//! Files on disk: preferences, the last known state and the battery history.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
        .join("gryzon")
}

pub fn config_path() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("config.json")
}
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Written next to the target and renamed, so readers never see half a file.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::File::create(&tmp)?.write_all(text.as_bytes())?;
    fs::rename(&tmp, path)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "auto", "en" or "pl".
    pub language: String,
    /// "auto", "light" or "dark".
    pub brightness: String,
    /// "auto" follows the Omarchy theme; otherwise "#rrggbb".
    pub color: String,
    pub notifications: bool,
    /// Show them during Do Not Disturb and over fullscreen windows too.
    pub through_quiet: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            brightness: "auto".into(),
            color: "auto".into(),
            notifications: true,
            through_quiet: false,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        fs::read_to_string(config_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&config_path(), &serde_json::to_string_pretty(self)?)
    }
}

/// What the bar shows. Survives the mouse sleeping, the receiver being unplugged and reboots.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    /// A receiver or a mouse is plugged in.
    pub present: bool,
    /// The mouse answers; `false` while it sleeps.
    pub online: bool,
    pub denied: bool,
    pub model: String,
    pub percent: Option<u8>,
    pub charging: bool,
    pub millivolts: Option<u16>,
    pub polling: Option<u32>,
    pub stages: Vec<u32>,
    pub active_stage: usize,
    /// When the battery was last read, in Unix seconds.
    pub seen: u64,
    /// Hours left at the pace since the last charge, sleep and nights included.
    pub hours_left: Option<u32>,
    /// Lowest level already announced since the last charge.
    pub warned: Option<u8>,
}

impl Live {
    pub fn path() -> PathBuf {
        state_dir().join("live.json")
    }
    pub fn load() -> Self {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&Self::path(), &serde_json::to_string(self)?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub at: u64,
    pub percent: u8,
    pub charging: bool,
}

const HISTORY_LIMIT: usize = 3000;

/// Battery readings, one per change, oldest first.
#[derive(Default)]
pub struct History {
    pub samples: Vec<Sample>,
}

impl History {
    fn path() -> PathBuf {
        state_dir().join("battery.csv")
    }

    pub fn load() -> Self {
        Self::parse(&fs::read_to_string(Self::path()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let line = |l: &str| {
            let mut f = l.split(',');
            Some(Sample {
                at: f.next()?.parse().ok()?,
                percent: f.next()?.parse().ok().filter(|p| *p <= 100)?,
                charging: f.next()? == "1",
            })
        };
        Self {
            samples: text.lines().filter_map(line).collect(),
        }
    }

    fn text(&self) -> String {
        self.samples
            .iter()
            .map(|s| format!("{},{},{}\n", s.at, s.percent, u8::from(s.charging)))
            .collect()
    }

    /// Returns whether the reading was new.
    pub fn push(&mut self, s: Sample) -> bool {
        if self
            .samples
            .last()
            .is_some_and(|l| (l.percent, l.charging) == (s.percent, s.charging))
        {
            return false;
        }
        self.samples.push(s);
        if self.samples.len() > HISTORY_LIMIT {
            self.samples.drain(..HISTORY_LIMIT / 10);
        }
        true
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&Self::path(), &self.text())
    }

    /// The stretch since the last charge.
    pub fn discharge(&self) -> &[Sample] {
        let s = &self.samples;
        let mut start = s.len();
        while start > 0 {
            let cur = s[start - 1];
            // One percent up is the gauge wavering; more is a charge nobody saw.
            let charged = s
                .get(start)
                .is_some_and(|next| next.percent > cur.percent + 1);
            if cur.charging || charged {
                break;
            }
            start -= 1;
        }
        &s[start..]
    }

    pub fn hours_left(&self, now: u64) -> Option<u32> {
        let run = self.discharge();
        let (first, last) = (run.first()?, run.last()?);
        let used = u64::from(first.percent.checked_sub(last.percent)?);
        let hours = now.max(last.at).saturating_sub(first.at) / 3600;
        // Less than this is noise, not a trend.
        if used < 3 || hours < 6 {
            return None;
        }
        u32::try_from(u64::from(last.percent) * hours / used).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(rows: &[(u64, u8, bool)]) -> History {
        let mut h = History::default();
        for &(hour, percent, charging) in rows {
            h.push(Sample {
                at: hour * 3600,
                percent,
                charging,
            });
        }
        h
    }

    #[test]
    fn estimate_uses_only_the_time_since_the_last_charge() {
        let h = history(&[
            (0, 50, false),
            (10, 20, false),
            (11, 30, true),
            (13, 100, true),
            (14, 100, false),
            (62, 90, false),
        ]);
        assert_eq!(h.discharge().len(), 2);
        assert_eq!(h.hours_left(62 * 3600), Some(90 * 48 / 10));
    }

    #[test]
    fn a_charge_that_was_not_seen_starts_a_new_run() {
        let h = history(&[
            (0, 50, false),
            (20, 30, false),
            (40, 90, false),
            (60, 85, false),
        ]);
        assert_eq!(h.discharge().len(), 2);
        assert_eq!(h.hours_left(60 * 3600), Some(85 * 20 / 5));
    }

    #[test]
    fn no_estimate_from_noise() {
        assert_eq!(history(&[]).hours_left(0), None);
        assert_eq!(
            history(&[(0, 65, false), (100, 64, false), (101, 65, false)]).hours_left(400_000),
            None
        );
        assert_eq!(
            history(&[(0, 65, false), (1, 60, false)]).hours_left(3600),
            None
        );
        assert_eq!(history(&[(0, 65, true)]).hours_left(3600), None);
    }

    #[test]
    fn history_file_round_trip_skips_damage() {
        let h = history(&[
            (1, 65, false),
            (2, 64, false),
            (2, 64, false),
            (3, 64, true),
        ]);
        assert_eq!(h.samples.len(), 3);
        assert_eq!(History::parse(&h.text()).samples, h.samples);
        assert_eq!(
            History::parse("x\n5,200,0\n5,50\n7,50,0\n").samples.len(),
            1
        );
    }

    #[test]
    fn old_state_files_still_load() {
        let l: Live = serde_json::from_str(r#"{"percent":65,"later":1}"#).unwrap();
        assert_eq!(l.percent, Some(65));
    }
}
