//! The battery history: what to draw, kept apart from how it is painted.

use std::cell::Cell;
use std::rc::Rc;

use crate::wording;
use gpui::{
    Bounds, Canvas, Hsla, PathBuilder, Pixels, Point, Window, canvas, fill, point, px, size,
};
use hub_core::{SAMPLE_INTERVAL, Sample, say};
use jiff::{Timestamp, Zoned};

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Day,
    Week,
    Month,
}

impl Range {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => say!("24 hours", "24 horas", "24 horas", "24 Stunden"),
            Self::Week => say!("7 days", "7 dias", "7 días", "7 Tage"),
            Self::Month => say!("30 days", "30 dias", "30 días", "30 Tage"),
        }
    }

    pub fn seconds(self) -> u64 {
        match self {
            Self::Day => 24 * 3600,
            Self::Week => 7 * 24 * 3600,
            Self::Month => 30 * 24 * 3600,
        }
    }

    /// Evenly spaced labels, from the oldest to now.
    pub fn axis(self, now: &Zoned) -> Vec<String> {
        let hour = |at: &Zoned| at.strftime("%H:%M").to_string();
        let (steps, format, last): (_, fn(&Zoned) -> String, _) = match self {
            Self::Day => (6, hour, say!("now", "agora", "ahora", "jetzt")),
            Self::Week => {
                (7, |at| wording::weekday(at).into(), say!("today", "hoje", "hoy", "heute"))
            }
            Self::Month => (5, wording::day, say!("today", "hoje", "hoy", "heute")),
        };
        let end = now.timestamp().as_second();
        let step = self.seconds() as i64 / steps;
        (1..=steps)
            .rev()
            .filter_map(|n| local(end - n * step, now))
            .map(|at| format(&at))
            .chain([last.to_owned()])
            .collect()
    }
}

fn local(second: i64, now: &Zoned) -> Option<Zoned> {
    Some(Timestamp::from_second(second).ok()?.to_zoned(now.time_zone().clone()))
}

/// Further apart than this, nobody knows what happened in between.
const GAP: u64 = 2 * SAMPLE_INTERVAL;

/// Samples to draw: those in the range, and one before it so the line enters from the edge.
pub fn visible(samples: &[Sample], start: u64) -> &[Sample] {
    let first = samples.partition_point(|s| s.at < start);
    &samples[first.saturating_sub(1)..]
}

/// The level at a moment, or `None` inside a gap.
pub fn level_at(samples: &[Sample], at: u64) -> Option<u8> {
    let next = samples.partition_point(|s| s.at <= at);
    let before = samples.get(next.checked_sub(1)?)?;
    match samples.get(next) {
        Some(after) if after.at - before.at <= GAP => Some(before.percent),
        // The last sample stands until the next one is due; an isolated one only for itself.
        _ => (at - before.at <= SAMPLE_INTERVAL).then_some(before.percent),
    }
}

/// Text for the position `fraction` of the chart, from 0 (oldest) to 1 (now).
pub fn describe(samples: &[Sample], range: Range, fraction: f32, now: &Zoned) -> String {
    let end = now.timestamp().as_second();
    let back = (f64::from(1. - fraction) * range.seconds() as f64) as i64;
    let level = level_at(samples, (end - back).max(0) as u64).map_or(
        say!("No reading", "Sem leitura", "Sin lectura", "Kein Messwert").into(),
        |percent| format!("{percent}%"),
    );
    let when = match (back, local(end - back, now)) {
        (0..60, _) | (_, None) => say!("now", "agora", "ahora", "jetzt").into(),
        (_, Some(at)) if at.date() == now.date() => at.strftime("%H:%M").to_string(),
        (_, Some(at)) => format!("{}, {}", wording::day(&at), at.strftime("%H:%M")),
    };
    format!("{level}, {when}")
}

pub struct Chart {
    pub samples: Vec<Sample>,
    /// How many seconds it shows. Between two ranges this is on its way.
    pub span: f64,
    pub now: u64,
    pub alert: u8,
    pub cursor: Option<f32>,
    pub line: Hsla,
    pub theme: Theme,
}

impl Chart {
    /// Reports its bounds through `bounds`, to turn mouse positions into moments.
    pub fn element(self, bounds: Rc<Cell<Bounds<Pixels>>>) -> Canvas<()> {
        canvas(move |b, _, _| bounds.set(b), move |b, (), window, _| self.paint(b, window))
    }

    fn paint(&self, b: Bounds<Pixels>, window: &mut Window) {
        let start = self.now.saturating_sub(self.span as u64);
        let height = |percent: u8| b.bottom() - b.size.height * (f32::from(percent) / 100.);
        let place = |s: &Sample| {
            let fraction = 1. - (self.now as f64 - s.at as f64) / self.span;
            point(b.left() + b.size.width * fraction as f32, height(s.percent))
        };
        for percent in [0, 50, 100] {
            let y = height(percent).min(b.bottom() - px(1.));
            let line = Bounds::new(point(b.left(), y), size(b.size.width, px(1.)));
            window.paint_quad(fill(line, self.theme.border));
        }

        let samples = visible(&self.samples, start);
        let mut runs = samples.chunk_by(|a, b| b.at - a.at <= GAP).peekable();
        while let Some(run) = runs.next() {
            let points: Vec<_> = run.iter().map(place).collect();
            let (first, last) = (points[0], points[points.len() - 1]);
            if points.len() == 1 {
                let dot = Bounds::centered_at(first, size(px(5.), px(5.)));
                window.paint_quad(fill(dot, self.line).corner_radii(px(2.5)));
            } else {
                let mut area = PathBuilder::fill();
                area.move_to(point(first.x, b.bottom()));
                points.iter().for_each(|p| area.line_to(*p));
                area.line_to(point(last.x, b.bottom()));
                area.close();
                paint(area, self.line.opacity(0.13), window);
                paint(line(&points, 2.5), self.line, window);
            }
            if let Some(next) = runs.peek() {
                let gap = line(&[last, place(&next[0])], 1.).dash_array(&[px(2.), px(4.)]);
                paint(gap, self.theme.text_muted, window);
            }
        }

        let y = height(self.alert);
        let alert = [point(b.left(), y), point(b.right(), y)];
        paint(line(&alert, 1.5).dash_array(&[px(4.), px(4.)]), self.theme.warning, window);

        if let Some(cursor) = self.cursor {
            let x = b.left() + (b.size.width - px(1.)) * cursor;
            let line = Bounds::new(point(x, b.top()), size(px(1.), b.size.height));
            window.paint_quad(fill(line, self.theme.text_muted));
        }
    }
}

fn line(points: &[Point<Pixels>], width: f32) -> PathBuilder {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(points[0]);
    points[1..].iter().for_each(|p| path.line_to(*p));
    path
}

fn paint(path: PathBuilder, color: Hsla, window: &mut Window) {
    // Fails only for shapes with nothing to draw.
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(points: &[(u64, u8)]) -> Vec<Sample> {
        points.iter().map(|&(at, percent)| Sample { at, percent, charging: false }).collect()
    }

    #[test]
    fn never_fills_a_gap_with_a_level() {
        let s = samples(&[(1000, 60), (4000, 58), (100_000, 40)]);
        assert_eq!(level_at(&s, 999), None);
        assert_eq!(level_at(&s, 3999), Some(60));
        assert_eq!(level_at(&s, 4000 + SAMPLE_INTERVAL), Some(58));
        assert_eq!(level_at(&s, 50_000), None);
        assert_eq!(level_at(&s, 100_000), Some(40));
        assert_eq!(level_at(&[], 5), None);
    }

    #[test]
    fn keeps_one_sample_before_the_range() {
        let s = samples(&[(10, 1), (20, 2), (30, 3)]);
        assert_eq!(visible(&s, 25).len(), 2);
        assert_eq!(visible(&s, 5).len(), 3);
        assert_eq!(visible(&s, 99).len(), 1);
        assert!(visible(&[], 5).is_empty());
    }

    #[test]
    fn labels_the_axis_and_the_cursor() {
        let now: Zoned = "2026-12-23T14:20[UTC]".parse().unwrap();
        assert_eq!(
            Range::Day.axis(&now),
            ["14:20", "18:20", "22:20", "02:20", "06:20", "10:20", "now"]
        );
        assert_eq!(Range::Week.axis(&now)[0], "Wed");
        assert_eq!(Range::Month.axis(&now)[0], "Nov 23");
        let end = now.timestamp().as_second() as u64;
        let s = samples(&[(end - 12 * 3600, 70), (end - 60, 46)]);
        assert_eq!(describe(&s, Range::Day, 1., &now), "46%, now");
        assert_eq!(describe(&s, Range::Day, 0.5, &now), "70%, 02:20");
        assert_eq!(describe(&s, Range::Day, 0., &now), "No reading, Dec 22, 14:20");
    }
}
