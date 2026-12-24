//! `gryzon watch`: a line of JSON for the bar whenever something changes.
//!
//! The receiver itself knows whether its mouse is awake, so asking it costs the mouse nothing.
//! The battery is only read right after the mouse wakes, when it reports a change, and every few
//! minutes while it is in use. A sleeping mouse is left alone and its last level stays on show.

use std::fs::TryLockError;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::hid::{self, Error};
use crate::lang::Lang;
use crate::mouse::{Mouse, State};
use crate::store::{self, Config, History, Live, Sample};

const ONLINE_EVERY: Duration = Duration::from_secs(4);
const BATTERY_EVERY: Duration = Duration::from_secs(300);
const LOOK_EVERY: Duration = Duration::from_secs(3);
const FOLLOW_EVERY: Duration = Duration::from_secs(2);
const LEVELS: [u8; 3] = [30, 20, 10];

/// Prints states and notices when nobody reads them any more.
struct Out {
    last: Option<Live>,
    print: bool,
}

impl Out {
    fn show(&mut self, live: &Live) -> bool {
        if self.last.as_ref() == Some(live) {
            return true;
        }
        self.last = Some(live.clone());
        if !self.print {
            return true;
        }
        let Ok(line) = serde_json::to_string(live) else {
            return true;
        };
        let mut out = std::io::stdout().lock();
        writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
    }

    /// Sleep, or wake early for the mouse. `false` once the reader is gone.
    fn wait(&self, mouse: Option<i32>, time: Duration) -> bool {
        let mut fds = Vec::new();
        fds.extend(self.print.then_some((1, 0)));
        fds.extend(mouse.map(|fd| (fd, libc::POLLIN)));
        let ready = hid::wait(&fds, time);
        !ready
            .iter()
            .any(|(fd, ev)| *fd == 1 && ev & (libc::POLLERR | libc::POLLHUP) != 0)
    }
}

pub fn run() -> std::io::Result<()> {
    watch(Out {
        last: None,
        print: true,
    })
}

/// The same work without the output, for the window's own process.
pub fn run_quietly() {
    if let Err(e) = watch(Out {
        last: None,
        print: false,
    }) {
        eprintln!("gryzon: {e}");
    }
}

fn watch(mut out: Out) -> std::io::Result<()> {
    let lock = hid::lock_file("watch.lock")?;
    // One bar per monitor means several watchers. The first does the work, the rest read along
    // and take over when it goes.
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {
                if !out.show(&Live::load()) || !out.wait(None, FOLLOW_EVERY) {
                    return Ok(());
                }
            }
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    lead(&mut out);
    Ok(())
}

fn lead(out: &mut Out) {
    let mut live = Live {
        present: false,
        online: false,
        denied: false,
        ..Live::load()
    };
    let mut history = History::load();
    loop {
        let link = match Mouse::find() {
            Ok(mouse) => {
                live.present = true;
                live.denied = false;
                follow_mouse(mouse, &mut live, &mut history, out)
            }
            Err(e) => {
                live.present = matches!(e, Error::Denied(_));
                live.denied = live.present;
                Some(())
            }
        };
        if link.is_none() {
            return;
        }
        live.online = false;
        if !publish(&live, out) || !out.wait(None, LOOK_EVERY) {
            return;
        }
        live.present = false;
    }
}

fn publish(live: &Live, out: &mut Out) -> bool {
    if out.last.as_ref() != Some(live)
        && let Err(e) = live.save()
    {
        eprintln!("gryzon: cannot save state: {e}");
    }
    out.show(live)
}

/// Runs until the receiver goes away (`Some`) or the bar does (`None`).
fn follow_mouse(
    mut mouse: Mouse,
    live: &mut Live,
    history: &mut History,
    out: &mut Out,
) -> Option<()> {
    let mut state = State::default();
    let mut identified = false;
    let mut last_read: Option<Instant> = None;
    let mut last_online: Option<Instant> = None;
    loop {
        if last_online.is_none_or(|t| t.elapsed() >= ONLINE_EVERY) {
            let online = match mouse.online() {
                Ok(o) => o,
                Err(Error::Missing | Error::Io(_)) => return Some(()),
                Err(_) => false,
            };
            last_online = Some(Instant::now());
            if online && !live.online {
                last_read = None;
            }
            live.online = online;
            if !online && mouse.superseded() {
                return Some(());
            }
        }
        if live.online && last_read.is_none_or(|t| t.elapsed() >= BATTERY_EVERY) {
            if !identified && let Ok((cid, mid)) = mouse.identify() {
                identified = true;
                live.model = crate::models::find(cid, mid)
                    .map_or_else(|| format!("ATK / VXE {cid},{mid}"), |m| m.name.to_owned());
            }
            match mouse.read_live(&mut state) {
                Ok(()) => {
                    last_read = Some(Instant::now());
                    take(live, &state, history);
                }
                Err(Error::Missing | Error::Io(_)) => return Some(()),
                // It fell asleep in between.
                Err(_) => live.online = false,
            }
        }
        if !publish(live, out) || !out.wait(Some(mouse.link.fd()), ONLINE_EVERY) {
            return None;
        }
        match mouse.link.take_changes() {
            Ok(0) => {}
            Ok(_) => {
                // Let a run of DPI clicks or writes finish, then look once.
                if !out.wait(None, Duration::from_millis(80)) {
                    return None;
                }
                last_read = None;
                last_online = None;
            }
            Err(_) => return Some(()),
        }
    }
}

fn take(live: &mut Live, state: &State, history: &mut History) {
    let b = state.battery;
    let at = store::now();
    live.percent = Some(b.percent);
    live.charging = b.charging;
    live.millivolts = b.millivolts;
    live.polling = state.polling;
    live.stages = state.stages.iter().map(|(x, _)| *x).collect();
    live.active_stage = state.active_stage;
    live.seen = at;
    if history.push(Sample {
        at,
        percent: b.percent,
        charging: b.charging,
    }) && let Err(e) = history.save()
    {
        eprintln!("gryzon: cannot save battery history: {e}");
    }
    live.hours_left = if b.charging {
        None
    } else {
        history.hours_left(at)
    };
    if let Some(level) = warning(&mut live.warned, b.percent, b.charging) {
        let config = Config::load();
        if config.notifications {
            notify(Lang::new(&config.language), &live.model, b.percent, level);
        }
    }
}

/// The level to announce now, if any. Each level is announced once per charge.
fn warning(warned: &mut Option<u8>, percent: u8, charging: bool) -> Option<u8> {
    if charging || percent > LEVELS[0] + 5 {
        *warned = None;
        return None;
    }
    let level = LEVELS.into_iter().filter(|l| percent <= *l).min()?;
    if warned.is_some_and(|w| w <= level) {
        return None;
    }
    *warned = Some(level);
    Some(level)
}

fn notify(lang: Lang, model: &str, percent: u8, level: u8) {
    let urgency = if level == LEVELS[2] {
        "critical"
    } else {
        "normal"
    };
    let child = Command::new("notify-send")
        .args([
            "--app-name=Gryzoń",
            "--icon=io.github.qwerpik.gryzon",
            "--urgency",
            urgency,
            "--",
        ])
        .arg(lang.charge_me())
        .arg(lang.battery_left(model, percent))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut c) = child {
        std::thread::spawn(move || c.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::warning;

    #[test]
    fn each_level_is_announced_once_per_charge() {
        let mut w = None;
        let levels = [40, 31, 30, 29, 30, 21, 20, 19, 20, 11, 10, 9, 3];
        let said: Vec<_> = levels
            .iter()
            .filter_map(|p| warning(&mut w, *p, false))
            .collect();
        assert_eq!(said, [30, 20, 10]);
        assert_eq!(warning(&mut w, 9, true), None);
        assert_eq!(warning(&mut w, 9, false), Some(10));
        // The gauge wavering around the level does not repeat it.
        let mut w = None;
        assert_eq!(warning(&mut w, 20, false), Some(20));
        assert_eq!(warning(&mut w, 22, false), None);
        assert_eq!(warning(&mut w, 20, false), None);
    }
}
