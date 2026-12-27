//! One step of a level: both the volume and the brightness turn 1% a step, so their numbers and bars glide instead of jumping.
//!
//! Kept apart from audio and brightness so both step the same way, and so the arithmetic can be tested without a device.

/// How much one four-finger step turns the volume or the brightness. The touchpad emits a step every 1.5 mm of travel
/// (see `touchpad`), so a swipe across the pad moves the level smoothly.
pub const STEP: f32 = 0.01;

/// A level (0 to 1) turned by `delta` steps of [`STEP`], kept between 0 and 1 and rounded to whole percents.
pub fn step_level(from: f32, delta: i32) -> f32 {
    let from = if from.is_nan() { 0.0 } else { from };
    ((from + delta as f32 * STEP).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::{STEP, step_level};

    #[test]
    fn a_step_is_one_percent_so_the_numbers_glide_for_volume_and_brightness_alike() {
        assert_eq!(STEP, 0.01);
        assert_eq!(step_level(0.5, 1), 0.51);
        assert_eq!(step_level(0.5, -1), 0.49);
        assert_eq!(step_level(0.99, 1), 1.0);
        assert_eq!(step_level(0.02, -1), 0.01);
        assert_eq!(step_level(0.01, -1), 0.0);
        assert_eq!(step_level(1.0, 1), 1.0);
        assert_eq!(step_level(0.0, -1), 0.0);
        assert_eq!(step_level(0.634, 1), 0.64);
        assert_eq!(step_level(0.634, -1), 0.62);
        assert_eq!(step_level(0.95, 5), 1.0, "five steps make five percent");
        assert_eq!(step_level(f32::NAN, 1), 0.01);
    }
}
