//! Gryzoń: settings and battery level for ATK / VXE wireless mice.

mod gui;
mod hid;
mod lang;
mod models;
mod mouse;
mod proto;
mod shapes;
mod store;
mod theme;
mod watch;

use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};

use hid::Error;
use mouse::{Change, Mouse, State};

const BUTTON_NAMES: [&str; proto::BUTTONS] =
    ["left", "right", "middle", "back", "forward", "bottom"];

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    /// Opens the window when left out.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Battery level; the last known one while the mouse sleeps
    Battery {
        #[arg(long)]
        json: bool,
    },
    /// Everything the mouse reports
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Switch to a DPI stage: a number from 1, or "next"
    Stage { stage: String },
    /// Set the DPI of a stage, e.g. `gryzon dpi 3 1600`
    Dpi {
        stage: usize,
        x: u32,
        /// Different vertical DPI
        y: Option<u32>,
    },
    /// Change one setting, e.g. `gryzon set polling 4000`
    Set {
        setting: Setting,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Give a button another job, e.g. `gryzon button forward play-pause`
    Button { button: String, action: String },
    /// List what a button can do
    Actions,
    /// Show the low battery notification now, as an example
    Notify,
    /// Print a line of JSON whenever something changes (for bars)
    Watch,
    /// Draw the window into PNG files without opening it
    #[cfg(feature = "snapshot")]
    Snapshot { dir: std::path::PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum Setting {
    /// 125 to 8000 Hz
    Polling,
    /// 1 to 8
    Stages,
    /// Millimetres, e.g. 1.2
    LiftOff,
    /// Milliseconds
    Debounce,
    /// Seconds until the mouse sleeps
    Sleep,
    /// on or off
    MotionSync,
    /// on or off
    AngleSnap,
    /// on or off
    Ripple,
    /// 0 basic, 1 competitive, 2 maximum
    SensorMode,
    /// Degrees, -30 to 30
    Rotation,
    /// 1 to 4
    Profile,
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        None => gui::run(),
        Some(c) => run(c),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gryzon: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn switch(value: &str) -> Result<bool> {
    match value {
        "on" | "1" | "true" => Ok(true),
        "off" | "0" | "false" => Ok(false),
        _ => bail!("use on or off"),
    }
}

fn change(setting: Setting, value: &str) -> Result<Change> {
    let number = || {
        value
            .parse::<u32>()
            .with_context(|| format!("{value} is not a number"))
    };
    let small = || {
        value
            .parse::<u8>()
            .with_context(|| format!("{value} is out of range"))
    };
    Ok(match setting {
        Setting::Polling => Change::Polling(number()?),
        Setting::Stages => Change::StageCount(number()? as usize),
        Setting::LiftOff => {
            let mm: f32 = value
                .parse()
                .context("lift-off is a number of millimetres")?;
            Change::LiftOff((mm * 10.0).round() as u8)
        }
        Setting::Debounce => Change::Debounce(small()?),
        Setting::Sleep => Change::Sleep(number()?),
        Setting::MotionSync => Change::MotionSync(switch(value)?),
        Setting::AngleSnap => Change::AngleSnap(switch(value)?),
        Setting::Ripple => Change::Ripple(switch(value)?),
        Setting::SensorMode => Change::SensorMode(small()?),
        Setting::Rotation => Change::Rotation(value.parse().context("rotation is in degrees")?),
        Setting::Profile => Change::Profile(
            small()?
                .checked_sub(1)
                .context("profiles are numbered from 1")?,
        ),
    })
}

fn apply(change: &Change) -> Result<()> {
    let mut m = Mouse::find()?;
    m.apply(change)?;
    println!("ok");
    Ok(())
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Battery { json } => battery(json),
        Command::Status { json } => {
            let s = Mouse::find()?.read_all()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                print_status(&s);
            }
            Ok(())
        }
        Command::Stage { stage } => {
            let mut m = Mouse::find()?;
            let i = if stage == "next" {
                m.identify()?;
                let mut s = State::default();
                m.read_live(&mut s)?;
                (s.active_stage + 1) % s.stage_count
            } else {
                let n: usize = stage.parse().context("a stage number or \"next\"")?;
                n.checked_sub(1).context("stages are numbered from 1")?
            };
            m.apply(&Change::ActiveStage(i))?;
            println!("ok");
            Ok(())
        }
        Command::Dpi { stage, x, y } => {
            let i = stage.checked_sub(1).context("stages are numbered from 1")?;
            apply(&Change::Dpi(i, x, y.unwrap_or(x)))
        }
        Command::Set { setting, value } => apply(&change(setting, &value)?),
        Command::Button { button, action } => {
            let i = BUTTON_NAMES
                .iter()
                .position(|b| *b == button)
                .with_context(|| format!("buttons: {}", BUTTON_NAMES.join(", ")))?;
            if proto::action(&action).is_none() {
                bail!("unknown action {action}; see `gryzon actions`");
            }
            apply(&Change::Button(i, action))
        }
        Command::Actions => {
            for a in proto::ACTIONS {
                println!("{}", a.id);
            }
            Ok(())
        }
        Command::Notify => {
            let last = store::Live::load();
            let percent = last.percent.context("the mouse has not been read yet")?;
            watch::example(&last.model, percent);
            Ok(())
        }
        Command::Watch => Ok(watch::run()?),
        #[cfg(feature = "snapshot")]
        Command::Snapshot { dir } => gui::snapshot::run(&dir),
    }
}

/// Reads the mouse when it is awake and falls back to what the watcher last saw.
fn battery(json: bool) -> Result<()> {
    let fresh = Mouse::find().and_then(|mut m| {
        if m.online()? {
            m.battery()
        } else {
            Err(Error::Asleep)
        }
    });
    let (percent, charging, asleep) = match fresh {
        Ok(b) => (b.percent, b.charging, false),
        Err(Error::Asleep) => {
            let last = store::Live::load();
            (last.percent.ok_or(Error::Asleep)?, last.charging, true)
        }
        Err(e) => return Err(e.into()),
    };
    if json {
        println!(
            "{}",
            serde_json::json!({"percent": percent, "charging": charging, "asleep": asleep})
        );
    } else {
        let note = match (charging, asleep) {
            (true, _) => " (charging)",
            (_, true) => " (asleep)",
            _ => "",
        };
        println!("{percent}%{note}");
    }
    Ok(())
}

fn print_status(s: &State) {
    let row = |k: &str, v: String| println!("{k:<14}{v}");
    let opt = |v: Option<String>| v.unwrap_or_else(|| "not available".into());
    let on = |v: Option<bool>| opt(v.map(|b| if b { "on" } else { "off" }.into()));
    row("Mouse", s.model.clone());
    row(
        "Sensor",
        if s.sensor.is_empty() {
            "unknown".into()
        } else {
            s.sensor.clone()
        },
    );
    let volts = s.battery.millivolts.map_or(String::new(), |v| {
        format!(", {:.2} V", f32::from(v) / 1000.0)
    });
    let charging = if s.battery.charging { ", charging" } else { "" };
    row(
        "Battery",
        format!("{}%{volts}{charging}", s.battery.percent),
    );
    row("Polling", opt(s.polling.map(|p| format!("{p} Hz"))));
    let stages: Vec<String> = s
        .stages
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let v = if x == y {
                x.to_string()
            } else {
                format!("{x}x{y}")
            };
            if i == s.active_stage {
                format!("[{v}]")
            } else {
                v
            }
        })
        .collect();
    row(
        "DPI",
        if stages.is_empty() {
            "not available".into()
        } else {
            stages.join("  ")
        },
    );
    row(
        "Lift-off",
        opt(s.lift_off.map(|l| format!("{:.1} mm", f32::from(l) / 10.0))),
    );
    row("Debounce", opt(s.debounce.map(|d| format!("{d} ms"))));
    row("Sleep", opt(s.sleep.map(|d| format!("after {d} s"))));
    row("Motion sync", on(s.motion_sync));
    row("Angle snap", on(s.angle_snap));
    row("Ripple", on(s.ripple));
    row("Sensor mode", opt(s.sensor_mode.map(|m| m.to_string())));
    row("Rotation", opt(s.rotation.map(|r| format!("{r}°"))));
    row("Profile", opt(s.profile.map(|p| (p + 1).to_string())));
    for (name, action) in BUTTON_NAMES.iter().zip(&s.buttons) {
        row(&format!("  {name}"), action.clone());
    }
    row("Firmware", s.firmware.clone());
    if let Some(r) = &s.receiver_firmware {
        row("Receiver", r.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        assert_eq!(
            change(Setting::LiftOff, "1.2").unwrap(),
            Change::LiftOff(12)
        );
        assert_eq!(
            change(Setting::MotionSync, "off").unwrap(),
            Change::MotionSync(false)
        );
        assert_eq!(change(Setting::Profile, "1").unwrap(), Change::Profile(0));
        assert!(change(Setting::Profile, "0").is_err());
        assert!(change(Setting::Debounce, "900").is_err());
        let cli = Cli::try_parse_from(["gryzon", "set", "rotation", "-5"]);
        assert!(cli.is_ok(), "negative numbers must not look like flags");
    }
}
