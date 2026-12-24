//! The thread that talks to the mouse, so the window never waits for the radio.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{Event, Job};
use crate::hid::{Error, Result, WRITTEN};
use crate::mouse::{Change, Mouse, State};
use crate::proto;

const TICK: Duration = Duration::from_millis(150);
const ONLINE_EVERY: Duration = Duration::from_secs(2);
const BATTERY_EVERY: Duration = Duration::from_secs(180);

/// `send` returns `false` once the window is gone.
pub fn run(jobs: &Receiver<Job>, send: impl Fn(Event) -> bool) {
    loop {
        let result = match Mouse::find() {
            Ok(mouse) => session(mouse, jobs, &send),
            Err(e) => Err(e),
        };
        let event = match result {
            Ok(()) => return,
            // Another connection to the same mouse took over.
            Err(Error::Asleep) => {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            Err(Error::Denied(_)) => Event::Denied,
            Err(_) => Event::Missing,
        };
        if !send(event)
            || !matches!(
                jobs.recv_timeout(Duration::from_secs(1)),
                Ok(_) | Err(RecvTimeoutError::Timeout)
            )
        {
            return;
        }
    }
}

/// One plugged-in receiver. `Ok` when the window closed, `Err` when the receiver went away.
fn session(mut mouse: Mouse, jobs: &Receiver<Job>, send: &impl Fn(Event) -> bool) -> Result<()> {
    let mut state: Option<State> = None;
    let mut online = false;
    let mut told_asleep = false;
    let mut checked: Option<Instant> = None;
    let mut read = Instant::now();
    loop {
        if checked.is_none_or(|t| t.elapsed() >= ONLINE_EVERY) {
            let was = online;
            online = match mouse.online() {
                Ok(o) => o,
                Err(e @ (Error::Missing | Error::Io(_))) => return Err(e),
                Err(_) => false,
            };
            checked = Some(Instant::now());
            if !online && mouse.superseded() {
                return Err(Error::Asleep);
            }
            // It may have been changed by its own buttons or another computer meanwhile.
            if online && (!was || state.is_none()) {
                match mouse.read_all() {
                    Ok(s) => {
                        state = Some(s.clone());
                        read = Instant::now();
                        told_asleep = false;
                        if !send(Event::State(Box::new(s))) {
                            return Ok(());
                        }
                    }
                    Err(e @ (Error::Missing | Error::Io(_))) => return Err(e),
                    Err(_) => online = false,
                }
            }
            if !online && !told_asleep {
                told_asleep = true;
                if !send(Event::Asleep) {
                    return Ok(());
                }
            }
        }

        match jobs.recv_timeout(TICK) {
            Ok(first) => {
                let batch = coalesce(std::iter::once(first).chain(jobs.try_iter()).collect());
                let mut failed = None;
                for job in batch {
                    let result = match job {
                        Job::Apply(c) => mouse.apply(&c),
                        Job::ResetButtons => reset_buttons(&mut mouse).inspect(|()| {
                            send(Event::ButtonsReset);
                        }),
                    };
                    if let Err(e) = result {
                        failed = Some(e);
                    }
                }
                if let Some(e) = failed {
                    let gone = matches!(e, Error::Missing);
                    if !send(Event::Failed(e)) {
                        return Ok(());
                    }
                    if gone {
                        return Err(Error::Missing);
                    }
                }
                // What the mouse really holds now, right or wrong.
                match mouse.read_all() {
                    Ok(s) => state = Some(s),
                    Err(e @ Error::Missing) => return Err(e),
                    Err(_) => {}
                }
                if let Some(s) = &state
                    && !send(Event::State(Box::new(s.clone())))
                {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }

        let news = mouse.link.take_changes()?;
        let Some(s) = &mut state else { continue };
        if news == 0 && !(online && read.elapsed() >= BATTERY_EVERY) {
            continue;
        }
        let result = if news & (proto::CHANGED_PROFILE | WRITTEN) != 0 {
            mouse.read_all().map(|new| *s = new)
        } else {
            mouse.read_live(s)
        };
        match result {
            Ok(()) => {
                read = Instant::now();
                if !send(Event::State(Box::new(s.clone()))) {
                    return Ok(());
                }
            }
            Err(e @ (Error::Missing | Error::Io(_))) => return Err(e),
            Err(_) => checked = None,
        }
    }
}

fn reset_buttons(mouse: &mut Mouse) -> Result<()> {
    // Left click comes first, so it is never missing.
    for (i, id) in proto::DEFAULT_BUTTONS.iter().enumerate() {
        match mouse.apply(&Change::Button(i, (*id).into())) {
            Err(Error::Rejected(_)) if i == 5 => {}
            r => r?,
        }
    }
    Ok(())
}

/// Clicking + ten times needs one write: keep the last change of each setting.
fn coalesce(jobs: Vec<Job>) -> Vec<Job> {
    let key = |j: &Job| match j {
        Job::Apply(Change::Dpi(i, ..)) => Some((std::mem::discriminant(&Change::Dpi(0, 0, 0)), *i)),
        Job::Apply(c @ Change::Button(i, _)) => Some((std::mem::discriminant(c), *i)),
        Job::Apply(c) => Some((std::mem::discriminant(c), 0)),
        Job::ResetButtons => None,
    };
    let keys: Vec<_> = jobs.iter().map(key).collect();
    jobs.into_iter()
        .enumerate()
        .filter(|(i, _)| keys[*i].is_none() || !keys[i + 1..].contains(&keys[*i]))
        .map(|(_, j)| j)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_change_of_each_setting_is_sent() {
        let jobs = vec![
            Job::Apply(Change::Dpi(0, 850, 850)),
            Job::Apply(Change::Dpi(1, 1600, 1600)),
            Job::Apply(Change::Polling(500)),
            Job::Apply(Change::Dpi(0, 900, 900)),
            Job::ResetButtons,
        ];
        let left: Vec<_> = coalesce(jobs)
            .into_iter()
            .map(|j| if let Job::Apply(c) = j { Some(c) } else { None })
            .collect();
        assert_eq!(
            left,
            [
                Some(Change::Dpi(1, 1600, 1600)),
                Some(Change::Polling(500)),
                Some(Change::Dpi(0, 900, 900)),
                None
            ]
        );
    }
}
