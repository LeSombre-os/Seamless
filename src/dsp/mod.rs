//! Traitements DSP temps réel sans allocation.

pub mod biquad;
pub mod crossfader;
pub mod effects;
pub mod eq;
pub mod filter;
pub mod limiter;
pub mod meter;

pub use biquad::{Biquad, BiquadCoefficients};
pub use crossfader::{gains, CrossfaderCurve};
pub use eq::{EqBand, ThreeBandEq};
pub use filter::BipolarFilter;
pub use limiter::{Limiter, CEILING_DBFS};
pub use meter::Meter;
