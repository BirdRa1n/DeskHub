//! The curve of a fan: how its points move, and how it is drawn.

use std::time::Instant;

use gpui::{Bounds, Canvas, PathBuilder, Pixels, canvas, fill, point, px, size};
use hub_core::{CurvePoint, FanMode, percent_at};

use crate::motion::{Motion, between};
use crate::theme::Theme;

/// Closer points could not be told apart.
const GAP: u8 = 2;

/// Moves one point as far as its neighbors and the minimum let it.
pub fn move_point(points: &mut [CurvePoint], at: usize, celsius: f32, percent: f32, minimum: u8) {
    if at >= points.len() {
        return;
    }
    let before = at.checked_sub(1).map(|n| points[n]);
    let after = points.get(at + 1);
    let low = before.map_or(0, |p| p.celsius + GAP);
    let high = after.map_or(FanMode::MAX_CELSIUS, |p| p.celsius.saturating_sub(GAP)).max(low);
    let slow = before.map_or(0, |p| p.percent).max(minimum);
    let fast = after.map_or(100, |p| p.percent).max(slow);
    let near = |value: f32, low: u8, high: u8| value.round().clamp(low.into(), high.into()) as u8;
    points[at] =
        CurvePoint { celsius: near(celsius, low, high), percent: near(percent, slow, fast) };
}

/// Adds a point in the middle of the widest part, on the line. Returns its number.
pub fn add_point(points: &mut Vec<CurvePoint>) -> Option<usize> {
    if points.len() >= FanMode::MAX_POINTS {
        return None;
    }
    let width = |at: &usize| points[*at].celsius - points[at - 1].celsius;
    let at = (1..points.len()).max_by_key(width).filter(|at| width(at) >= GAP * 2)?;
    let celsius = points[at - 1].celsius + width(&at) / 2;
    let percent = percent_at(points, celsius.into());
    points.insert(at, CurvePoint { celsius, percent });
    Some(at)
}

/// The line of a curve over all temperatures: how warm, and how fast.
pub type Outline = Vec<(f32, f32)>;

pub fn outline(points: &[CurvePoint], minimum: u8) -> Outline {
    let place = |p: &CurvePoint| (f32::from(p.celsius), f32::from(p.percent.max(minimum)));
    let (Some(first), Some(last)) = (points.first().map(place), points.last().map(place)) else {
        return Vec::new();
    };
    let mut line = Vec::with_capacity(points.len() + 2);
    line.push((0., first.1));
    line.extend(points.iter().map(place));
    line.push((FanMode::MAX_CELSIUS.into(), last.1));
    line.dedup_by_key(|p| p.0);
    line
}

/// The speed that a line has at a temperature.
pub fn speed_at(line: &[(f32, f32)], celsius: f32) -> f32 {
    let next = line.partition_point(|p| p.0 < celsius);
    match (next.checked_sub(1).and_then(|n| line.get(n)), line.get(next)) {
        (Some(a), Some(b)) => between(a.1, b.1, (celsius - a.0) / (b.0 - a.0)),
        (Some(end), None) | (None, Some(end)) => end.1,
        (None, None) => 0.,
    }
}

/// The line as it is drawn, on its way from one curve to another one.
pub struct Morph {
    from: Outline,
    to: Outline,
    share: Motion,
}

impl Default for Morph {
    fn default() -> Self {
        Self { from: Vec::new(), to: Vec::new(), share: Motion::at(1.) }
    }
}

impl Morph {
    /// Whether it still moves. With `at_once` the line does not wait.
    pub fn step(
        &mut self,
        line: Option<Outline>,
        at_once: bool,
        now: Instant,
        still: bool,
    ) -> bool {
        let Some(line) = line else {
            *self = Self::default();
            return false;
        };
        if self.to.is_empty() || (at_once && self.to != line) {
            *self = Self { to: line, ..Self::default() };
        } else if self.to != line {
            self.from = self.outline();
            self.to = line;
            self.share = Motion::at(0.);
            self.share.go(1., now);
        }
        self.share.step(now, still)
    }

    pub fn at(&self, celsius: f32) -> f32 {
        let to = speed_at(&self.to, celsius);
        match self.share.value() {
            1. => to,
            share => between(speed_at(&self.from, celsius), to, share),
        }
    }

    pub fn outline(&self) -> Outline {
        if self.share.value() == 1. {
            return self.to.clone();
        }
        let mut corners: Vec<f32> = self.from.iter().chain(&self.to).map(|p| p.0).collect();
        corners.sort_by(f32::total_cmp);
        corners.dedup();
        corners.into_iter().map(|celsius| (celsius, self.at(celsius))).collect()
    }
}

pub struct Plot {
    pub line: Outline,
    pub minimum: u8,
    /// From here on every fan runs at full speed.
    pub limit: Option<u8>,
    /// The temperature now.
    pub now: Option<u8>,
    pub theme: Theme,
}

impl Plot {
    pub fn element(self) -> Canvas<()> {
        canvas(|_, _, _| {}, move |b, (), window, _| self.paint(b, window))
    }

    fn paint(&self, b: Bounds<Pixels>, window: &mut gpui::Window) {
        let place = |celsius: f32, percent: f32| {
            point(
                b.left() + b.size.width * (celsius / f32::from(FanMode::MAX_CELSIUS)),
                b.bottom() - b.size.height * (percent / 100.),
            )
        };
        for percent in [0., 50., 100.] {
            let y = place(0., percent).y.min(b.bottom() - px(1.));
            let line = Bounds::new(point(b.left(), y), size(b.size.width, px(1.)));
            window.paint_quad(fill(line, self.theme.border));
        }
        let line: Vec<_> = self.line.iter().map(|p| place(p.0, p.1)).collect();
        if !line.is_empty() {
            let mut area = PathBuilder::fill();
            area.move_to(place(0., 0.));
            line.iter().for_each(|p| area.line_to(*p));
            area.line_to(place(100., 0.));
            area.close();
            if let Ok(area) = area.build() {
                window.paint_path(area, self.theme.quiet_accent.opacity(0.12));
            }
        }
        let mut stroke = |points: &[gpui::Point<Pixels>], width, dash: &[Pixels], color| {
            let mut path = PathBuilder::stroke(px(width));
            if !dash.is_empty() {
                path = path.dash_array(dash);
            }
            path.move_to(points[0]);
            points[1..].iter().for_each(|p| path.line_to(*p));
            // Fails only for shapes with nothing to draw.
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        let floor = [place(0., self.minimum.into()), place(100., self.minimum.into())];
        stroke(&floor, 1., &[px(2.), px(4.)], self.theme.text_muted);
        if let Some(limit) = self.limit {
            let line = [place(limit.into(), 0.), place(limit.into(), 100.)];
            stroke(&line, 1.5, &[px(4.), px(4.)], self.theme.warning);
        }
        if line.is_empty() {
            return;
        }
        stroke(&line, 2.5, &[], self.theme.quiet_accent);
        if let Some(now) = self.now.map(f32::from) {
            let percent = speed_at(&self.line, now);
            stroke(&[place(now, 0.), place(now, percent)], 1., &[], self.theme.text_muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn points() -> Vec<CurvePoint> {
        let FanMode::Curve { points, .. } = FanMode::curve("cpu") else { unreachable!() };
        points
    }

    fn check(points: &[CurvePoint]) {
        FanMode::Curve { sensor: "cpu".into(), points: points.into() }.check().unwrap();
    }

    #[test]
    fn a_moved_point_stays_between_its_neighbors() {
        for at in 0..4 {
            for (celsius, percent) in [(-50., -50.), (500., 500.), (-50., 500.), (500., -50.)] {
                let mut points = points();
                move_point(&mut points, at, celsius, percent, 30);
                check(&points);
                assert!(points[at].percent >= 30);
            }
        }
        let mut points = points();
        move_point(&mut points, 1, 55.4, 41.6, 30);
        assert_eq!(points[1], CurvePoint { celsius: 55, percent: 42 });
        move_point(&mut points, 9, 1., 1., 30);
        check(&points);
    }

    #[test]
    fn a_curve_goes_over_to_another_one() {
        let mut now = Instant::now();
        let step = Duration::from_millis(16);
        let point = |(celsius, percent)| CurvePoint { celsius, percent };
        let low = outline(&[(40, 20), (60, 40)].map(point), 30);
        assert_eq!(
            low,
            [(0., 30.), (40., 30.), (60., 40.), (100., 40.)],
            "never below the minimum"
        );
        let high = outline(&[(50, 80), (90, 100)].map(point), 30);
        let mut morph = Morph::default();
        assert!(
            !morph.step(Some(low.clone()), false, now, false),
            "the first one is there at once"
        );
        assert_eq!(morph.outline(), low);
        assert!(morph.step(Some(high.clone()), false, now, false));
        assert_eq!(morph.at(50.), 35., "begins on the line before");
        for _ in 0..6 {
            now += step;
            morph.step(Some(high.clone()), false, now, false);
        }
        let there = morph.at(50.);
        assert!(there > 40. && there < 80., "{there}");
        assert!(morph.outline().windows(2).all(|p| p[0].0 < p[1].0));
        while morph.step(Some(high.clone()), false, now, false) {
            now += step;
        }
        assert_eq!(morph.outline(), high);
        assert!(!morph.step(Some(low.clone()), true, now, false), "a dragged point is not late");
        assert_eq!(morph.outline(), low);
        morph.step(None, false, now, false);
        assert!(!morph.step(Some(high.clone()), false, now, false), "nothing was there before");
        assert_eq!(morph.outline(), high);
    }

    #[test]
    fn new_points_are_on_the_line_until_there_are_enough() {
        let mut points = points();
        let before = points.clone();
        assert_eq!(add_point(&mut points), Some(1));
        assert_eq!(points[1], CurvePoint { celsius: 50, percent: 40 });
        assert_eq!(percent_at(&points, 70.), percent_at(&before, 70.));
        while add_point(&mut points).is_some() {
            check(&points);
        }
        assert_eq!(points.len(), FanMode::MAX_POINTS);
        let tight = [(40, 30), (42, 50)].map(|(celsius, percent)| CurvePoint { celsius, percent });
        assert_eq!(add_point(&mut tight.to_vec()), None);
    }
}
