//! Breakpoint gain envelopes (audition-only source gains and voice fades).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvPoint {
    pub time: f64,
    /// Linear gain, usually 0..1.
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Envelope {
    pub points: Vec<EnvPoint>,
}

impl Envelope {
    pub fn constant(gain: f64) -> Self {
        Self { points: vec![EnvPoint { time: 0.0, gain }] }
    }

    /// Build from `(time, gain)` pairs; points are sorted by time.
    pub fn new(points: &[(f64, f64)]) -> Self {
        let mut points: Vec<EnvPoint> = points.iter().map(|&(time, gain)| EnvPoint { time, gain }).collect();
        points.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        Self { points }
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Gain at time `t`. An empty envelope is unity gain. Before the first
    /// point the first gain holds; after the last point the last gain holds;
    /// between points the gain is linearly interpolated.
    pub fn value_at(&self, t: f64) -> f64 {
        if self.points.is_empty() {
            return 1.0;
        }
        let mut pts: Vec<&EnvPoint> = self.points.iter().collect();
        pts.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        if t <= pts[0].time {
            return pts[0].gain;
        }
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if t >= a.time && t <= b.time {
                if (b.time - a.time).abs() < 1e-12 {
                    return b.gain;
                }
                let u = (t - a.time) / (b.time - a.time);
                return a.gain + (b.gain - a.gain) * u;
            }
        }
        pts[pts.len() - 1].gain
    }

    /// Time after which the envelope is permanently zero, if it ever is.
    pub fn end_of_sound(&self) -> Option<f64> {
        let mut pts: Vec<&EnvPoint> = self.points.iter().collect();
        pts.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        let last = pts.last()?;
        if last.gain > 0.0 {
            return None;
        }
        // Walk back while the gain stays zero.
        let mut end = last.time;
        for p in pts.iter().rev() {
            if p.gain > 0.0 {
                break;
            }
            end = p.time;
        }
        Some(end)
    }

    /// Shift every point in time.
    pub fn shifted(&self, offset: f64) -> Envelope {
        Envelope {
            points: self.points.iter().map(|p| EnvPoint { time: p.time + offset, gain: p.gain }).collect(),
        }
    }

    pub fn last_time(&self) -> f64 {
        self.points.iter().map(|p| p.time).fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_and_holds() {
        let e = Envelope::new(&[(2.0, 1.0), (0.0, 0.0), (4.0, 0.5)]);
        assert_eq!(e.value_at(-1.0), 0.0);
        assert!((e.value_at(1.0) - 0.5).abs() < 1e-12);
        assert!((e.value_at(3.0) - 0.75).abs() < 1e-12);
        assert_eq!(e.value_at(10.0), 0.5);
        assert_eq!(Envelope::default().value_at(3.0), 1.0);
    }

    #[test]
    fn end_of_sound() {
        let e = Envelope::new(&[(0.0, 1.0), (6.0, 1.0), (12.0, 0.0), (14.0, 0.0)]);
        assert_eq!(e.end_of_sound(), Some(12.0));
        assert_eq!(Envelope::constant(1.0).end_of_sound(), None);
    }
}
