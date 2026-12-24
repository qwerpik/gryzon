//! The window. A worker thread owns the mouse; this side only shows its state and sends changes.

#[cfg(feature = "snapshot")]
pub mod snapshot;
mod worker;

// Generated code.
#[allow(
    clippy::all,
    clippy::unwrap_used,
    clippy::expect_used,
    missing_debug_implementations
)]
mod ui {
    slint::include_modules!();
}

use std::cell::RefCell;
use std::fs::TryLockError;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use anyhow::Result;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use ui::{App, Connection, Message, Shapes, Stage};
pub use ui::{AppWindow, Palette, Theme};

use crate::hid::{self, Error};
use crate::lang::Lang;
use crate::mouse::{Change, State};
use crate::store::{self, Config, History, Live, Sample};
use crate::theme::{self, Desktop};
use crate::{models, proto, shapes, watch};

pub const APP_ID: &str = "io.github.qwerpik.gryzon";
const WEBSITE: &str = "https://github.com/qwerpik/gryzon";
const LANGUAGES: [&str; 3] = ["auto", "en", "pl"];
const BRIGHTNESS: [&str; 3] = ["auto", "light", "dark"];
const CHART_DAYS: u64 = 30;

/// What the worker reports.
#[derive(Debug)]
pub enum Event {
    Missing,
    Denied,
    /// Asleep. Settings read earlier stay on screen.
    Asleep,
    State(Box<State>),
    Failed(Error),
    ButtonsReset,
}

pub enum Job {
    Apply(Change),
    ResetButtons,
}

struct View {
    app: AppWindow,
    state: Option<State>,
    config: Config,
    lang: Lang,
    desktop: Desktop,
    jobs: Option<Sender<Job>>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn with_view(f: impl FnOnce(&mut View)) {
    VIEW.with_borrow_mut(|v| {
        if let Some(v) = v {
            f(v);
        }
    });
}

pub fn run() -> Result<()> {
    let lock = hid::lock_file("window.lock")?;
    if let Err(TryLockError::WouldBlock) = lock.try_lock() {
        raise_existing();
        return Ok(());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .select()
        .ok();
    let app = AppWindow::new()?;
    slint::set_xdg_app_id(APP_ID)?;
    let (tx, rx) = std::sync::mpsc::channel();
    build(&app, Config::load(), theme::desktop(), Some(tx));
    std::thread::spawn(move || {
        worker::run(&rx, |event| {
            slint::invoke_from_event_loop(move || with_view(|v| v.on(event))).is_ok()
        });
    });
    // Keeps the battery history going when no bar does.
    std::thread::spawn(watch::run_quietly);

    let theme_timer = slint::Timer::default();
    theme_timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(2),
        || {
            with_view(|v| {
                if let Some(d) = theme::omarchy()
                    && d != v.desktop
                {
                    v.desktop = d;
                    v.paint();
                }
            });
        },
    );
    app.run()?;
    VIEW.take();
    Ok(())
}

/// Wayland does not let a program raise its own window, so ask Hyprland.
fn raise_existing() {
    let hyprctl = |args: &[&str]| {
        let out = Command::new("hyprctl")
            .args(args)
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let address = hyprctl(&["clients", "-j"])
        .and_then(|text| serde_json::from_str::<Vec<serde_json::Value>>(&text).ok())
        .and_then(|windows| {
            let ours = windows.iter().find(|w| w["class"] == APP_ID)?;
            ours["address"].as_str().map(str::to_owned)
        });
    let raised = address.is_some_and(|a| {
        let lua = format!("hl.dsp.focus({{ window = \"address:{a}\" }})");
        let ok = |r: Option<String>| r.as_deref() == Some("ok");
        ok(hyprctl(&["dispatch", &lua]))
            || ok(hyprctl(&[
                "dispatch",
                "focuswindow",
                &format!("address:{a}"),
            ]))
    });
    if !raised {
        eprintln!("gryzon: the window is already open");
    }
}

fn build(app: &AppWindow, config: Config, desktop: Desktop, jobs: Option<Sender<Job>>) {
    let g = app.global::<Shapes>();
    g.on_ring(|a, b, w, p| shapes::ring(a, b, w, p).into());
    g.on_cookie(|n, d, t| shapes::cookie(n, d, t).into());
    g.on_chart(|data, width, area| shapes::chart(&data, width, area).into());
    let lang = Lang::new(&config.language);
    let view = View {
        app: app.clone_strong(),
        state: None,
        config,
        lang,
        desktop,
        jobs,
    };
    view.paint();
    view.translate();
    view.preferences();
    connect(app);
    VIEW.set(Some(view));
    with_view(|v| v.last_known());
}

fn strings(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::from(Rc::new(VecModel::from_iter(
        items.into_iter().map(SharedString::from),
    )))
}

/// Replace a list only when it differs, so untouched rows keep their animations.
fn update_strings(
    old: ModelRc<SharedString>,
    items: Vec<String>,
    set: impl FnOnce(ModelRc<SharedString>),
) {
    use slint::Model;
    let same = old.row_count() == items.len() && old.iter().zip(&items).all(|(a, b)| a == *b);
    if !same {
        set(strings(items));
    }
}

fn update_stages(app: &App, items: Vec<Stage>) {
    use slint::Model;
    let old = app.get_stages();
    if old.row_count() == items.len() {
        for (i, s) in items.into_iter().enumerate() {
            if old.row_data(i).as_ref() != Some(&s) {
                old.set_row_data(i, s);
            }
        }
    } else {
        app.set_stages(ModelRc::from(Rc::new(VecModel::from(items))));
    }
}

fn index(at: Option<usize>) -> i32 {
    at.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

fn flag(v: Option<bool>) -> i32 {
    v.map_or(-1, i32::from)
}

/// DPI spans three decades, so the slider is logarithmic.
fn dpi_to_pos(dpi: u32, (min, max): (u32, u32)) -> f32 {
    let (lo, hi) = (min.max(50) as f32, max as f32);
    ((dpi as f32 / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

fn pos_to_dpi(pos: f32, (min, max): (u32, u32)) -> u32 {
    let (lo, hi) = (min.max(50) as f32, max as f32);
    let raw = lo * (hi / lo).powf(pos.clamp(0.0, 1.0));
    // Round steps by hand, exact ones with the buttons.
    let step = if raw < 3200.0 {
        50.0
    } else if raw < 10_000.0 {
        100.0
    } else {
        500.0
    };
    ((raw / step).round() * step).clamp(min as f32, max as f32) as u32
}

fn short(n: u32) -> String {
    match n {
        1000.. if n.is_multiple_of(1000) => format!("{}K", n / 1000),
        _ => n.to_string(),
    }
}

impl View {
    fn on(&mut self, event: Event) {
        let g = self.app.global::<App>();
        match event {
            Event::Missing | Event::Denied => {
                if self.state.take().is_some() && matches!(event, Event::Missing) {
                    g.set_message(Message::Missing);
                }
                g.set_online(false);
                g.set_connection(if matches!(event, Event::Denied) {
                    Connection::Denied
                } else {
                    Connection::Searching
                });
            }
            Event::Asleep => {
                g.set_online(false);
                if self.state.is_none() {
                    g.set_connection(Connection::Asleep);
                }
            }
            Event::State(s) => {
                self.state = Some(*s);
                g.set_online(true);
                self.show();
                self.battery_trend();
                g.set_connection(Connection::Ready);
            }
            Event::Failed(e) => g.set_message(match e {
                Error::Missing => Message::Missing,
                Error::Denied(_) => Message::Denied,
                Error::Asleep => Message::Asleep,
                Error::NotKept => Message::NotKept,
                Error::NoLeftClick => Message::NoLeftClick,
                Error::Io(_) | Error::Rejected(_) => {
                    eprintln!("gryzon: {e}");
                    Message::Failed
                }
            }),
            Event::ButtonsReset => g.set_message(Message::ButtonsReset),
        }
    }

    /// Before the mouse answers: the level it had last time.
    fn last_known(&mut self) {
        let live = Live::load();
        self.app
            .global::<App>()
            .set_percent(live.percent.map_or(-1, i32::from));
    }

    fn show(&self) {
        let Some(s) = &self.state else { return };
        let g = self.app.global::<App>();
        g.set_percent(i32::from(s.battery.percent));
        g.set_charging(s.battery.charging);
        g.set_volts(
            s.battery
                .millivolts
                .map_or(String::new(), |v| {
                    let text = format!("{:.2} V", f32::from(v) / 1000.0);
                    if self.lang == Lang::Pl {
                        text.replace('.', ",")
                    } else {
                        text
                    }
                })
                .into(),
        );
        g.set_model(s.model.as_str().into());
        g.set_sensor(s.sensor.as_str().into());
        g.set_firmware(s.firmware.as_str().into());
        g.set_receiver(s.receiver_firmware.clone().unwrap_or_default().into());

        let label = |&(x, y): &(u32, u32)| {
            if x == y {
                x.to_string()
            } else {
                format!("{x} × {y}")
            }
        };
        let stages = s.stages.iter().map(|d| Stage {
            label: label(d).into(),
            pos: dpi_to_pos(d.0, s.dpi_range),
        });
        update_stages(&g, stages.collect());
        update_strings(
            g.get_stage_labels(),
            s.stages.iter().map(|d| d.0.to_string()).collect(),
            |m| {
                g.set_stage_labels(m);
            },
        );
        g.set_active_stage(index(Some(s.active_stage)));

        let rates = polling_rates(s);
        g.set_polling(index(
            s.polling.and_then(|p| rates.iter().position(|r| *r == p)),
        ));
        update_strings(
            g.get_polling_options(),
            rates.into_iter().map(short).collect(),
            |m| {
                g.set_polling_options(m);
            },
        );
        let sleep = proto::SLEEP_SECONDS;
        // A value set elsewhere still shows the control, with nothing chosen.
        g.set_sleep(
            s.sleep
                .map_or(-1, |v| index(sleep.iter().position(|o| *o == v)).max(0)),
        );
        let sleep_text = |v: u32| {
            if v < 60 {
                format!("{v} s")
            } else {
                format!("{} min", v / 60)
            }
        };
        update_strings(g.get_sleep_options(), sleep.map(sleep_text).to_vec(), |m| {
            g.set_sleep_options(m);
        });
        g.set_debounce(s.debounce.map_or(-1, |v| {
            index(proto::DEBOUNCE_MS.iter().position(|o| *o == v)).max(0)
        }));
        update_strings(
            g.get_debounce_options(),
            proto::DEBOUNCE_MS.map(|v| format!("{v} ms")).to_vec(),
            |m| g.set_debounce_options(m),
        );
        let mm = |v: &u8| {
            let text = format!("{}.{} mm", v / 10, v % 10);
            if self.lang == Lang::Pl {
                text.replace('.', ",")
            } else {
                text
            }
        };
        update_strings(
            g.get_lift_options(),
            s.lift_off_choices.iter().map(mm).collect(),
            |m| {
                g.set_lift_options(m);
            },
        );
        g.set_lift(index(
            s.lift_off
                .and_then(|v| s.lift_off_choices.iter().position(|o| *o == v)),
        ));
        g.set_sensor_mode(s.sensor_mode.map_or(-1, i32::from));
        g.set_has_rotation(s.rotation.is_some());
        g.set_rotation(i32::from(s.rotation.unwrap_or(0)));
        g.set_motion_sync(flag(s.motion_sync));
        g.set_angle_snap(flag(s.angle_snap));
        g.set_ripple(flag(s.ripple));
        update_strings(g.get_buttons(), s.buttons.clone(), |m| g.set_buttons(m));
    }

    fn battery_trend(&self) {
        let now = store::now();
        self.trend(&History::load(), now);
    }

    fn trend(&self, history: &History, now: u64) {
        let g = self.app.global::<App>();
        let hours = history
            .hours_left(now)
            .map(|h| self.lang.duration(u64::from(h) * 60));
        g.set_estimate(hours.unwrap_or_default().into());
        let since = now.saturating_sub(CHART_DAYS * 86_400);
        let recent: Vec<Sample> = history
            .samples
            .iter()
            .copied()
            .filter(|s| s.at >= since)
            .collect();
        let data = shapes::chart_data(&recent, now);
        let span = recent
            .first()
            .filter(|_| data.is_some())
            .map(|f| now.saturating_sub(f.at));
        g.set_chart(data.unwrap_or_default().into());
        g.set_chart_span(
            span.map(|s| self.lang.duration(s / 60))
                .unwrap_or_default()
                .into(),
        );
    }

    fn paint(&self) {
        let seed = theme::parse_hex(&self.config.color);
        theme::apply(&self.app, self.desktop, &self.config.brightness, seed);
        let first = self.desktop.accent.unwrap_or(theme::SEEDS[0]);
        let seeds = std::iter::once(first).chain(theme::SEEDS).map(theme::color);
        self.app
            .global::<App>()
            .set_seeds(ModelRc::from(Rc::new(VecModel::from_iter(seeds))));
    }

    fn translate(&self) {
        if let Err(e) = slint::select_bundled_translation(self.lang.code()) {
            eprintln!("gryzon: {e}");
        }
    }

    fn preferences(&self) {
        let g = self.app.global::<App>();
        let at = |list: &[&str], v: &str| index(list.iter().position(|l| *l == v)).max(0);
        g.set_version(env!("CARGO_PKG_VERSION").into());
        g.set_language(at(&LANGUAGES, &self.config.language));
        g.set_brightness(at(&BRIGHTNESS, &self.config.brightness));
        let seed = theme::parse_hex(&self.config.color);
        g.set_color(
            seed.and_then(|c| theme::SEEDS.iter().position(|s| *s == c))
                .map_or(0, |i| i as i32 + 1),
        );
        g.set_notifications(self.config.notifications);
        g.set_through_quiet(self.config.through_quiet);
    }

    fn save(&mut self, change: impl FnOnce(&mut Config)) {
        change(&mut self.config);
        if let Err(e) = self.config.save() {
            eprintln!("gryzon: cannot save preferences: {e}");
        }
        self.lang = Lang::new(&self.config.language);
        self.preferences();
        self.paint();
        self.show();
        self.battery_trend();
    }

    /// Show the change at once; the worker corrects the picture if the mouse disagrees.
    fn change(&mut self, change: Change) {
        if let Some(s) = &mut self.state {
            s.preview(&change);
        }
        self.show();
        if let Some(tx) = &self.jobs {
            tx.send(Job::Apply(change)).ok();
        }
    }

    fn set_dpi(&mut self, i: i32, new: impl FnOnce(u32) -> u32) {
        let Some(s) = &self.state else { return };
        let i = i as usize;
        let Some(&(x, _)) = s.stages.get(i) else {
            return;
        };
        let Some(model) = models::find(s.cid, s.mid) else {
            return;
        };
        let dpi = proto::snap_dpi(model.sensor, new(x));
        self.change(Change::Dpi(i, dpi, dpi));
    }
}

/// Rates this link can do.
fn polling_rates(s: &State) -> Vec<u32> {
    proto::POLLING
        .iter()
        .map(|(_, hz)| *hz)
        .filter(|hz| *hz <= s.max_polling)
        .collect()
}

fn connect(app: &AppWindow) {
    let g = app.global::<App>();
    let send = |c: Change| with_view(|v| v.change(c));
    g.on_set_stage(move |i| send(Change::ActiveStage(i as usize)));
    g.on_set_count(move |n| send(Change::StageCount(n as usize)));
    g.on_set_dpi(|i, pos| {
        with_view(|v| {
            let range = v.state.as_ref().map_or((50, 1000), |s| s.dpi_range);
            v.set_dpi(i, |_| pos_to_dpi(pos, range));
        });
    });
    g.on_nudge_dpi(|i, dir| {
        with_view(|v| {
            v.set_dpi(i, |x| {
                if dir > 0 {
                    x + 50
                } else {
                    x.saturating_sub(50)
                }
            })
        });
    });
    // Called while drawing, when the view may be borrowed: the range travels in the property.
    g.on_dpi_text(|pos| {
        VIEW.with(|v| {
            let range = v.try_borrow().ok().and_then(|v| {
                v.as_ref()
                    .and_then(|v| v.state.as_ref())
                    .map(|s| s.dpi_range)
            });
            range
                .map_or_else(String::new, |r| pos_to_dpi(pos, r).to_string())
                .into()
        })
    });
    g.on_set_polling(|i| {
        with_view(|v| {
            let rate = v
                .state
                .as_ref()
                .and_then(|s| polling_rates(s).get(i as usize).copied());
            if let Some(hz) = rate {
                v.change(Change::Polling(hz));
            }
        });
    });
    g.on_set_sleep(move |i| send(Change::Sleep(proto::SLEEP_SECONDS[i as usize])));
    g.on_set_debounce(move |i| send(Change::Debounce(proto::DEBOUNCE_MS[i as usize])));
    g.on_set_lift(|i| {
        with_view(|v| {
            let mm = v
                .state
                .as_ref()
                .and_then(|s| s.lift_off_choices.get(i as usize).copied());
            if let Some(mm) = mm {
                v.change(Change::LiftOff(mm));
            }
        });
    });
    g.on_set_sensor_mode(move |m| send(Change::SensorMode(m as u8)));
    g.on_set_rotation(move |deg| send(Change::Rotation(deg as i8)));
    g.on_set_motion_sync(move |on| send(Change::MotionSync(on)));
    g.on_set_angle_snap(move |on| send(Change::AngleSnap(on)));
    g.on_set_ripple(move |on| send(Change::Ripple(on)));
    g.on_set_button(move |i, id| send(Change::Button(i as usize, id.into())));
    g.on_reset_buttons(|| {
        with_view(|v| {
            if let Some(tx) = &v.jobs {
                tx.send(Job::ResetButtons).ok();
            }
        });
    });

    g.on_set_language(|i| {
        with_view(|v| {
            v.save(|c| c.language = LANGUAGES[i as usize].into());
            v.translate();
        });
    });
    g.on_set_brightness(|i| {
        with_view(|v| v.save(|c| c.brightness = BRIGHTNESS[i as usize].into()))
    });
    g.on_set_color(|i| {
        with_view(|v| {
            v.save(|c| {
                c.color = match i {
                    1.. => format!("#{:06x}", theme::SEEDS[i as usize - 1]),
                    _ => "auto".into(),
                }
            });
        });
    });
    g.on_set_notifications(|on| with_view(|v| v.save(|c| c.notifications = on)));
    g.on_set_through_quiet(|on| with_view(|v| v.save(|c| c.through_quiet = on)));
    g.on_open_website(|| {
        let child = Command::new("xdg-open")
            .arg(WEBSITE)
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut c) = child {
            std::thread::spawn(move || c.wait());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_slider() {
        let range = (50, 50_000);
        for dpi in [50, 400, 800, 1600, 3200, 6400, 26_000, 50_000] {
            assert_eq!(pos_to_dpi(dpi_to_pos(dpi, range), range), dpi);
        }
        assert_eq!(pos_to_dpi(0.0, (10, 42_000)), 50);
        assert_eq!(short(8000), "8K");
        assert_eq!(short(125), "125");
    }
}
