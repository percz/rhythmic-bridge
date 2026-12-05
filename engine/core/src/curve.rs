//! Interpolation curves for the morph progress (section 11 of the brief).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub t: f64,
    pub value: f64,
}

/// Maps normalised transition time `t ∈ [0, 1]` to morph progress `p ∈ [0, 1]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Curve {
    Linear,
    Smoothstep,
    /// `t^exponent`; exponent > 1 eases in (slow start), < 1 eases out.
    Exponential { exponent: f64 },
    /// `stages` discrete levels including 0 and 1 (stages ≥ 2).
    Stepped { stages: u32 },
    /// Piecewise-linear through user keyframes; (0,0) and (1,1) are implied
    /// when absent.
    Keyframes { points: Vec<Keyframe> },
}

impl Default for Curve {
    fn default() -> Self {
        Curve::Linear
    }
}

impl Curve {
    pub const NAMES: [&'static str; 5] = ["linear", "smoothstep", "exponential", "stepped", "keyframes"];

    pub fn name(&self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Smoothstep => "smoothstep",
            Curve::Exponential { .. } => "exponential",
            Curve::Stepped { .. } => "stepped",
            Curve::Keyframes { .. } => "keyframes",
        }
    }

    pub fn from_name(name: &str) -> Option<Curve> {
        match name {
            "linear" => Some(Curve::Linear),
            "smoothstep" => Some(Curve::Smoothstep),
            "exponential" => Some(Curve::Exponential { exponent: 2.0 }),
            "stepped" => Some(Curve::Stepped { stages: 5 }),
            "keyframes" => Some(Curve::Keyframes { points: vec![] }),
            _ => None,
        }
    }

    /// Evaluate the curve. Input is clamped to [0, 1]; output is in [0, 1]
    /// and monotonic for every variant (keyframes are sorted by `t`).
    pub fn eval(&self, t: f64) -> f64 {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Curve::Linear => t,
            Curve::Smoothstep => t * t * (3.0 - 2.0 * t),
            Curve::Exponential { exponent } => {
                let e = if exponent.is_finite() && *exponent > 0.0 { *exponent } else { 2.0 };
                t.powf(e)
            }
            Curve::Stepped { stages } => {
                let s = (*stages).max(2) as f64;
                let level = (t * s).floor().min(s - 1.0);
                level / (s - 1.0)
            }
            Curve::Keyframes { points } => {
                let mut pts: Vec<Keyframe> = points
                    .iter()
                    .filter(|k| k.t.is_finite() && k.value.is_finite())
                    .map(|k| Keyframe { t: k.t.clamp(0.0, 1.0), value: k.value.clamp(0.0, 1.0) })
                    .collect();
                pts.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
                if pts.first().map(|k| k.t > 0.0).unwrap_or(true) {
                    pts.insert(0, Keyframe { t: 0.0, value: 0.0 });
                }
                if pts.last().map(|k| k.t < 1.0).unwrap_or(true) {
                    pts.push(Keyframe { t: 1.0, value: 1.0 });
                }
                for w in pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if t >= a.t && t <= b.t {
                        if (b.t - a.t).abs() < 1e-12 {
                            return b.value;
                        }
                        let u = (t - a.t) / (b.t - a.t);
                        return a.value + (b.value - a.value) * u;
                    }
                }
                pts.last().map(|k| k.value).unwrap_or(t)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_fixed() {
        let curves = vec![
            Curve::Linear,
            Curve::Smoothstep,
            Curve::Exponential { exponent: 2.0 },
            Curve::Exponential { exponent: 0.5 },
            Curve::Stepped { stages: 5 },
            Curve::Keyframes { points: vec![Keyframe { t: 0.3, value: 0.8 }] },
        ];
        for c in curves {
            assert!((c.eval(0.0)).abs() < 1e-12, "{c:?} at 0");
            assert!((c.eval(1.0) - 1.0).abs() < 1e-12, "{c:?} at 1");
            assert!((c.eval(-5.0)).abs() < 1e-12);
            assert!((c.eval(7.0) - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn smoothstep_midpoint_and_monotonic() {
        let c = Curve::Smoothstep;
        assert!((c.eval(0.5) - 0.5).abs() < 1e-12);
        let mut prev = 0.0;
        for i in 0..=100 {
            let v = c.eval(i as f64 / 100.0);
            assert!(v >= prev - 1e-12);
            prev = v;
        }
    }

    #[test]
    fn stepped_levels() {
        let c = Curve::Stepped { stages: 5 };
        assert_eq!(c.eval(0.1), 0.0);
        assert_eq!(c.eval(0.25), 0.25);
        assert_eq!(c.eval(0.5), 0.5);
        assert_eq!(c.eval(0.79), 0.75);
        assert_eq!(c.eval(0.81), 1.0);
        assert_eq!(Curve::Stepped { stages: 1 }.eval(0.6), 1.0);
    }

    #[test]
    fn keyframes_interpolate() {
        let c = Curve::Keyframes {
            points: vec![Keyframe { t: 0.5, value: 0.25 }, Keyframe { t: 0.25, value: 0.1 }],
        };
        assert!((c.eval(0.125) - 0.05).abs() < 1e-12);
        assert!((c.eval(0.375) - 0.175).abs() < 1e-12);
        assert!((c.eval(0.75) - 0.625).abs() < 1e-12);
    }

    #[test]
    fn names_round_trip() {
        for n in Curve::NAMES {
            assert_eq!(Curve::from_name(n).unwrap().name(), n);
        }
    }

    #[test]
    fn serde_tagged() {
        let s = serde_json::to_string(&Curve::Exponential { exponent: 3.0 }).unwrap();
        assert_eq!(s, r#"{"type":"exponential","exponent":3.0}"#);
        let c: Curve = serde_json::from_str(r#"{"type":"stepped","stages":4}"#).unwrap();
        assert_eq!(c, Curve::Stepped { stages: 4 });
    }
}
