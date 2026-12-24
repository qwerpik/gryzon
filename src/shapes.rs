//! SVG path data for the outlines Slint cannot draw on its own. All fit a 200x200 box.

use std::f32::consts::TAU;
use std::fmt::Write;

use crate::store::Sample;

const RIPPLES: f32 = 13.0;

fn polyline(points: impl Iterator<Item = (f32, f32)>) -> String {
    let mut out = String::new();
    for (i, (x, y)) in points.enumerate() {
        let _ = write!(out, "{}{x:.2} {y:.2} ", if i == 0 { 'M' } else { 'L' });
    }
    out
}

/// An arc clockwise from the top between two fractions of a turn, rippled by `wave` (0 to 1).
pub fn ring(from: f32, to: f32, wave: f32, phase: f32) -> String {
    if to <= from {
        return String::new();
    }
    let steps = ((to - from) * 260.0).ceil().max(2.0) as usize;
    polyline((0..=steps).map(|i| {
        let t = from + (to - from) * i as f32 / steps as f32;
        // Flat at both ends, so a full ring closes and the caps sit on the track.
        let ends = ((t - from).min(to - t) * 40.0).clamp(0.0, 1.0);
        let r = 88.0 + 3.8 * wave * ends * ((t * RIPPLES - phase) * TAU).sin();
        let (sin, cos) = (t * TAU).sin_cos();
        (100.0 + r * sin, 100.0 - r * cos)
    }))
}

/// A round shape with `points` soft bumps; `depth` 0 is a circle.
pub fn cookie(points: i32, depth: f32, turn: f32) -> String {
    let n = points.clamp(3, 24) as f32;
    let mut out = polyline((0..240).map(|i| {
        let a = i as f32 / 240.0 * TAU;
        let r = 98.0 * (1.0 - depth + depth * (n * a).cos());
        let (sin, cos) = (a + turn * TAU).sin_cos();
        (100.0 + r * sin, 100.0 - r * cos)
    }));
    out.push('Z');
    out
}

/// Battery readings as "time,level" pairs from 0 to 1. `None` until they span half an hour.
pub fn chart_data(samples: &[Sample], now: u64) -> Option<String> {
    let (first, last) = (samples.first()?, samples.last()?);
    let span = now
        .max(last.at)
        .checked_sub(first.at)
        .filter(|s| *s >= 1800)? as f32;
    let mut out = String::new();
    for s in samples {
        let _ = write!(
            out,
            "{:.4},{:.2} ",
            (s.at - first.at) as f32 / span,
            f32::from(s.percent) / 100.0
        );
    }
    let _ = write!(out, "1,{:.2}", f32::from(last.percent) / 100.0);
    Some(out)
}

/// `chart_data` drawn in a box 100 high and `width` wide.
pub fn chart(data: &str, width: f32, area: bool) -> String {
    let points = data.split_whitespace().filter_map(|p| {
        let (x, y) = p.split_once(',')?;
        Some((
            x.parse::<f32>().ok()? * width,
            94.0 - y.parse::<f32>().ok()? * 86.0,
        ))
    });
    let mut out = polyline(points);
    if area && !out.is_empty() {
        let _ = write!(out, "L{width:.2} 100 L0 100 Z");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_box() {
        for path in [
            ring(0.0, 1.0, 1.0, 0.3),
            ring(0.2, 0.4, 0.0, 0.0),
            cookie(9, 0.1, 0.4),
        ] {
            for n in path.replace(['M', 'L', 'Z'], " ").split_whitespace() {
                assert!((0.0..=200.0).contains(&n.parse::<f32>().unwrap()), "{n}");
            }
        }
        assert!(ring(0.5, 0.4, 1.0, 0.0).is_empty());
    }

    #[test]
    fn chart_needs_some_time() {
        let s = |at, percent| Sample {
            at,
            percent,
            charging: false,
        };
        assert!(chart_data(&[], 0).is_none());
        assert!(chart_data(&[s(0, 65)], 60).is_none());
        let data = chart_data(&[s(0, 100), s(3600, 50)], 7200).unwrap();
        assert_eq!(
            chart(&data, 300.0, false),
            "M0.00 8.00 L150.00 51.00 L300.00 51.00 "
        );
        assert!(chart(&data, 300.0, true).ends_with("Z"));
        assert!(chart("", 300.0, true).is_empty());
    }
}
