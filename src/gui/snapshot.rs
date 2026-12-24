//! Draws every page into PNG files with demo data and Slint's software renderer.
//! Nothing opens on the screen. For the README and for looking at changes.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};

use super::ui::{App, Connection, Message};
use super::{AppWindow, build, with_view};
use crate::models;
use crate::mouse::{Battery, State};
use crate::store::{Config, History, Sample};
use crate::theme::Desktop;

struct Offscreen(Rc<MinimalSoftwareWindow>);

thread_local! {
    /// A clock of our own, so animations finish without waiting for them.
    static CLOCK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        CLOCK.get()
    }
}

const SIZE: (u32, u32) = (1080, 710);
const SCALE: u32 = 2;

fn save(window: &MinimalSoftwareWindow, path: &Path) -> Result<()> {
    let (w, h) = (SIZE.0 * SCALE, SIZE.1 * SCALE);
    let mut buf = vec![PremultipliedRgbaColor::default(); (w * h) as usize];
    let mut draw = || {
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
    };
    // A page only exists, and starts moving, once it has been drawn.
    draw();
    for _ in 0..80 {
        CLOCK.set(CLOCK.get() + Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
    draw();
    let mut img = image::RgbaImage::new(w, h);
    for (px, c) in img.pixels_mut().zip(&buf) {
        *px = image::Rgba([c.red, c.green, c.blue, 255]);
    }
    Ok(img.save(path)?)
}

fn demo() -> State {
    let model = models::find(1, 53);
    let sensor = models::Sensor::Paw3955;
    State {
        model: model.map_or("Mouse", |m| m.name).into(),
        cid: 1,
        mid: 53,
        sensor: sensor.name().into(),
        firmware: "5.20".into(),
        receiver_firmware: Some("5.01".into()),
        wireless: true,
        battery: Battery {
            percent: 65,
            charging: false,
            millivolts: Some(4013),
        },
        polling: Some(1000),
        max_polling: 8000,
        stages: [400, 800, 1600, 3200].map(|d| (d, d)).to_vec(),
        stage_count: 4,
        active_stage: 2,
        dpi_range: sensor.range(),
        lift_off: Some(12),
        lift_off_choices: sensor.lift_off().iter().map(|(_, mm)| *mm).collect(),
        debounce: Some(1),
        motion_sync: Some(true),
        angle_snap: Some(false),
        ripple: Some(false),
        sleep: Some(60),
        sensor_mode: Some(0),
        rotation: Some(4),
        buttons: ["left", "right", "middle", "back", "play-pause", "dpi-cycle"]
            .map(Into::into)
            .to_vec(),
        profile: Some(0),
    }
}

fn demo_history(now: u64) -> History {
    let mut h = History::default();
    let levels = [
        31u8, 24, 19, 14, 100, 97, 93, 90, 86, 83, 79, 76, 72, 70, 67, 65,
    ];
    for (i, percent) in levels.into_iter().enumerate() {
        let hours = (levels.len() - i) as u64 * 15 + (i as u64 * 7) % 5;
        h.push(Sample {
            at: now - hours * 3600,
            percent,
            charging: false,
        });
    }
    h
}

pub fn run(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen(window.clone())))
        .map_err(|e| anyhow!("{e}"))?;
    let app = AppWindow::new()?;
    let desktop = Desktop {
        accent: Some(0x7A_A2F7),
        dark: true,
    };
    let config = Config {
        language: "en".into(),
        ..Config::default()
    };
    build(&app, config, desktop, None);
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: SCALE as f32,
    });
    window.set_size(PhysicalSize::new(SIZE.0 * SCALE, SIZE.1 * SCALE));
    app.show()?;

    let g = app.global::<App>();
    g.set_percent(65);
    save(&window, &dir.join("waiting.png"))?;
    let now = crate::store::now();
    with_view(|v| {
        v.state = Some(demo());
        v.show();
        v.trend(&demo_history(now), now);
    });
    g.set_online(true);
    g.set_connection(Connection::Ready);
    for (i, name) in ["home", "dpi", "sensor", "buttons", "settings"]
        .iter()
        .enumerate()
    {
        app.set_page(i as i32);
        save(&window, &dir.join(format!("{name}.png")))?;
    }
    app.set_page(3);
    save(&window, &dir.join("buttons.png"))?;
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(700.0, 400.0),
    });
    save(&window, &dir.join("buttons-hover.png"))?;
    app.set_picking(4);
    save(&window, &dir.join("picker.png"))?;
    app.set_picking(-1);

    with_view(|v| {
        v.config.language = "pl".into();
        v.lang = crate::lang::Lang::Pl;
        v.desktop.dark = false;
        v.translate();
        v.paint();
        v.show();
        v.trend(&demo_history(now), now);
    });
    for (i, name) in ["home", "dpi", "sensor", "buttons", "settings"]
        .iter()
        .enumerate()
    {
        app.set_page(i as i32);
        save(&window, &dir.join(format!("pl-light-{name}.png")))?;
    }
    g.set_message(Message::Asleep);
    save(&window, &dir.join("message.png"))?;
    app.hide()?;
    Ok(())
}
