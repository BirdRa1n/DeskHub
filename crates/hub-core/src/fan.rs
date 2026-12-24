//! Fans and temperatures inside the computer, and what the user can ask of a fan.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub celsius: u8,
    pub percent: u8,
}

/// Who decides the speed of a fan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FanMode {
    /// The computer itself: the BIOS, or the driver of a graphics card.
    #[default]
    Auto,
    /// Always the same percentage.
    Fixed(u8),
    /// By the temperature of one sensor.
    Curve { sensor: String, points: Vec<CurvePoint> },
}

impl FanMode {
    pub const MAX_POINTS: usize = 8;
    /// Curves end here, as the limits of the sensors are below.
    pub const MAX_CELSIUS: u8 = 100;

    pub fn curve(sensor: &str) -> Self {
        let points = [(40, 30), (60, 50), (75, 80), (85, 100)];
        let points = points.map(|(celsius, percent)| CurvePoint { celsius, percent }).into();
        Self::Curve { sensor: sensor.into(), points }
    }

    /// Why this cannot be asked of a fan. The helper checks it again, whoever asks.
    pub fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::Auto => Ok(()),
            Self::Fixed(percent) if *percent <= 100 => Ok(()),
            Self::Fixed(_) => Err("A speed goes up to 100%."),
            Self::Curve { points, .. } => {
                if !(2..=Self::MAX_POINTS).contains(&points.len()) {
                    return Err("A curve has 2 to 8 points.");
                }
                if points.iter().any(|p| p.percent > 100 || p.celsius > Self::MAX_CELSIUS) {
                    return Err("A curve goes up to 100 °C and 100%.");
                }
                let rises =
                    |p: &[CurvePoint]| p[0].celsius < p[1].celsius && p[0].percent <= p[1].percent;
                if !points.windows(2).all(rises) {
                    return Err("A curve never slows a fan down as it gets hotter.");
                }
                Ok(())
            }
        }
    }
}

/// The speed at a temperature, on straight lines between the points.
pub fn percent_at(points: &[CurvePoint], celsius: f32) -> u8 {
    let next = points.partition_point(|p| f32::from(p.celsius) <= celsius);
    let Some(before) = next.checked_sub(1).map(|at| points[at]) else {
        return points.first().map_or(100, |p| p.percent);
    };
    let Some(after) = points.get(next) else { return before.percent };
    let part = (celsius - f32::from(before.celsius)) / f32::from(after.celsius - before.celsius);
    let rise = f32::from(after.percent.saturating_sub(before.percent));
    (f32::from(before.percent) + rise * part).round() as u8
}

/// Why a fan went back to the computer although the user chose a speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FanFault {
    /// A temperature that it depends on cannot be read.
    SensorLost,
    /// It did not turn at the speed that was asked for.
    Stopped,
    /// Something else set another speed.
    Changed,
    /// It did not take the speed.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FanState {
    /// Can only be read here.
    ReadOnly,
    Auto,
    Controlled,
    /// Full speed, because something is too hot.
    TooHot,
    Fault(FanFault),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fan {
    pub id: String,
    pub name: String,
    pub rpm: Option<u32>,
    pub percent: Option<u8>,
    /// Slower than this is never set.
    pub minimum: u8,
    /// The temperature that it protects. Without it the fan is not controlled.
    pub guard: String,
    pub state: FanState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sensor {
    pub id: String,
    pub name: String,
    /// `None` when it does not answer.
    pub celsius: Option<u8>,
    /// From here on every controlled fan runs at full speed. `None` when it has no such limit.
    pub limit: Option<u8>,
}

/// What the helper sees.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanReport {
    pub fans: Vec<Fan>,
    pub sensors: Vec<Sensor>,
    /// What was found and what is missing, for a person who looks for the reason.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanRule {
    pub id: String,
    pub mode: FanMode,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[(u8, u8)]) -> FanMode {
        let points = points.iter().map(|&(celsius, percent)| CurvePoint { celsius, percent });
        FanMode::Curve { sensor: "cpu".into(), points: points.collect() }
    }

    #[test]
    fn follows_the_lines_and_stays_level_outside() {
        let FanMode::Curve { points, .. } = curve(&[(40, 30), (60, 50), (80, 100)]) else {
            unreachable!()
        };
        let speeds = [-5., 40., 50., 60., 70., 80., 120.].map(|t| percent_at(&points, t));
        assert_eq!(speeds, [30, 30, 40, 50, 75, 100, 100]);
        assert_eq!(percent_at(&[], 40.), 100, "nothing to go by");
    }

    #[test]
    fn refuses_curves_that_make_no_sense() {
        assert!(FanMode::curve("cpu").check().is_ok());
        assert!(FanMode::Fixed(101).check().is_err());
        let wrong: [&[(u8, u8)]; 6] = [
            &[],
            &[(40, 50)],
            &[(40, 50), (40, 60)],
            &[(40, 50), (60, 40)],
            &[(40, 50), (101, 60)],
            &[(40, 50), (60, 101)],
        ];
        assert!(wrong.iter().all(|points| curve(points).check().is_err()));
        let many: Vec<_> = (0..9).map(|n| (n * 10, 50)).collect();
        assert!(curve(&many).check().is_err());
    }
}
