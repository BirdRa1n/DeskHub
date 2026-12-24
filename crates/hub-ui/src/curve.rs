//! The curve of a fan: how its points move, and how it is drawn.

use gpui::{Bounds, Canvas, PathBuilder, Pixels, canvas, fill, point, px, size};
use hub_core::{CurvePoint, FanMode, percent_at};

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

pub struct Plot {
    pub points: Vec<CurvePoint>,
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
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else { return };
        let speed = |p: &CurvePoint| f32::from(p.percent.max(self.minimum));
        let mut line = vec![place(0., speed(first))];
        line.extend(self.points.iter().map(|p| place(p.celsius.into(), speed(p))));
        line.push(place(100., speed(last)));
        stroke(&line, 2., &[], self.theme.accent);
        if let Some(now) = self.now.map(f32::from) {
            let percent = percent_at(&self.points, now).max(self.minimum);
            stroke(&[place(now, 0.), place(now, percent.into())], 1., &[], self.theme.text_muted);
        }
    }
}

#[cfg(test)]
mod tests {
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
