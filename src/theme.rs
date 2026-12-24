//! Material dynamic colour, seeded from the Omarchy theme or a colour of choice.

use std::path::PathBuf;
use std::process::Command;

use material_colors::color::Rgb;
use material_colors::theme::ThemeBuilder;
use slint::{Color, ComponentHandle};

use crate::gui::{AppWindow, Palette, Theme};

pub const SEEDS: [u32; 6] = [0x4C6FFF, 0x00897B, 0x4B8B2B, 0xE0A100, 0xE8590C, 0xD6336C];
const DEFAULT: u32 = SEEDS[0];

/// Accent and darkness of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktop {
    pub accent: Option<u32>,
    pub dark: bool,
}

fn omarchy_file() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    state.join("omarchy/current/theme/colors.toml")
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.strip_prefix('#')?;
    (s.len() == 6)
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}

fn parse_omarchy(text: &str) -> Desktop {
    let value = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
        })
    };
    let dark = match value("mode").as_deref() {
        Some(mode) => mode != "light",
        // Older themes only have colours.
        None => value("background")
            .and_then(|b| parse_hex(&b))
            .is_none_or(|b| {
                let [_, r, g, b] = b.to_be_bytes().map(u32::from);
                r * 3 + g * 6 + b < 1280
            }),
    };
    Desktop {
        accent: value("accent").and_then(|a| parse_hex(&a)),
        dark,
    }
}

/// `None` when this is not an Omarchy desktop.
pub fn omarchy() -> Option<Desktop> {
    std::fs::read_to_string(omarchy_file())
        .ok()
        .map(|t| parse_omarchy(&t))
}

pub fn desktop() -> Desktop {
    omarchy().unwrap_or_else(|| {
        let out = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output();
        let light = out.is_ok_and(|o| {
            let s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.contains("default") || s.contains("light")
        });
        Desktop {
            accent: None,
            dark: !light,
        }
    })
}

pub fn color(rgb: u32) -> Color {
    Color::from_argb_encoded(0xFF00_0000 | rgb)
}

pub fn apply(app: &AppWindow, desktop: Desktop, brightness: &str, seed: Option<u32>) {
    let dark = match brightness {
        "light" => false,
        "dark" => true,
        _ => desktop.dark,
    };
    let seed = seed.or(desktop.accent).unwrap_or(DEFAULT);
    let theme = ThemeBuilder::with_source(Rgb::from_u32(seed)).build();
    let s = if dark {
        &theme.schemes.dark
    } else {
        &theme.schemes.light
    };
    let c = |rgb: Rgb| Color::from_rgb_u8(rgb.red, rgb.green, rgb.blue);
    let t = app.global::<Theme>();
    t.set_dark(dark);
    t.set_primary(c(s.primary));
    t.set_on_primary(c(s.on_primary));
    t.set_primary_container(c(s.primary_container));
    t.set_on_primary_container(c(s.on_primary_container));
    t.set_secondary(c(s.secondary));
    t.set_on_secondary(c(s.on_secondary));
    t.set_secondary_container(c(s.secondary_container));
    t.set_on_secondary_container(c(s.on_secondary_container));
    t.set_tertiary(c(s.tertiary));
    t.set_on_tertiary(c(s.on_tertiary));
    t.set_tertiary_container(c(s.tertiary_container));
    t.set_on_tertiary_container(c(s.on_tertiary_container));
    t.set_error(c(s.error));
    t.set_on_error(c(s.on_error));
    t.set_error_container(c(s.error_container));
    t.set_on_error_container(c(s.on_error_container));
    t.set_surface(c(s.surface));
    t.set_surface_dim(c(s.surface_dim));
    t.set_surface_bright(c(s.surface_bright));
    t.set_surface_container_lowest(c(s.surface_container_lowest));
    t.set_surface_container_low(c(s.surface_container_low));
    t.set_surface_container(c(s.surface_container));
    t.set_surface_container_high(c(s.surface_container_high));
    t.set_surface_container_highest(c(s.surface_container_highest));
    t.set_on_surface(c(s.on_surface));
    t.set_on_surface_variant(c(s.on_surface_variant));
    t.set_outline(c(s.outline));
    t.set_outline_variant(c(s.outline_variant));
    t.set_inverse_surface(c(s.inverse_surface));
    t.set_inverse_on_surface(c(s.inverse_on_surface));
    t.set_scrim(c(s.scrim));
    app.global::<Palette>().set_color_scheme(if dark {
        slint::language::ColorScheme::Dark
    } else {
        slint::language::ColorScheme::Light
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omarchy_colors() {
        let d =
            parse_omarchy("mode = \"dark\"\n\naccent = \"#7aa2f7\"\nbackground = \"#1a1b26\"\n");
        assert_eq!(
            d,
            Desktop {
                accent: Some(0x7AA2F7),
                dark: true
            }
        );
        assert!(!parse_omarchy("background = \"#eff1f5\"").dark);
        assert!(parse_omarchy("background = \"#1a1b26\"").dark);
        assert_eq!(parse_omarchy("accent = \"blue\"").accent, None);
    }
}
