//! One step of a level: the step size is a setting (1% by default for both volume and brightness, so the numbers glide), and
//! the arithmetic is kept here so it can be tested without a device.

/// A level (0 to 1) turned by `delta` steps of `step` (e.g. 0.01 for 1%), kept between 0 and 1 and rounded to whole percents.
pub fn step_level(from: f32, delta: i32, step: f32) -> f32 {
    let from = if from.is_nan() { 0.0 } else { from };
    let step = if step.is_finite() { step.abs() } else { 0.01 };
    ((from + delta as f32 * step).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::step_level;

    #[test]
    fn a_one_percent_step_glides_and_stays_inside() {
        assert_eq!(step_level(0.5, 1, 0.01), 0.51);
        assert_eq!(step_level(0.5, -1, 0.01), 0.49);
        assert_eq!(step_level(0.99, 1, 0.01), 1.0);
        assert_eq!(step_level(0.02, -1, 0.01), 0.01);
        assert_eq!(step_level(0.01, -1, 0.01), 0.0);
        assert_eq!(step_level(1.0, 1, 0.01), 1.0);
        assert_eq!(step_level(0.0, -1, 0.01), 0.0);
        assert_eq!(step_level(0.634, 1, 0.01), 0.64);
        assert_eq!(step_level(0.634, -1, 0.01), 0.62);
        assert_eq!(step_level(0.95, 5, 0.01), 1.0, "five steps make five percent");
        assert_eq!(step_level(f32::NAN, 1, 0.01), 0.01);
    }

    #[test]
    fn the_step_size_is_a_setting_from_one_to_ten_percent() {
        assert_eq!(step_level(0.5, 1, 0.05), 0.55);
        assert_eq!(step_level(0.5, -1, 0.05), 0.45);
        assert_eq!(step_level(0.5, 2, 0.02), 0.54);
        assert_eq!(step_level(0.5, 1, f32::NAN), 0.51, "a broken step falls back to 1%");
        assert_eq!(step_level(0.5, 1, -0.02), 0.52, "the size is always positive");
    }
}
