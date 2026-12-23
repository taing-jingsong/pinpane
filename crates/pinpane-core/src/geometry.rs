//! Platform-independent geometry (plan §6, §11.1). Coordinate mapping is added with interaction.

/// Largest size with the aspect ratio of `width`×`height` that fits in `max_width`×`max_height`.
/// Inputs must be positive.
pub fn fit(width: f64, height: f64, max_width: f64, max_height: f64) -> (f64, f64) {
    let scale = (max_width / width).min(max_height / height);
    (width * scale, height * scale)
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fit_keeps_aspect_and_stays_inside_box() {
        assert_eq!(fit(1600.0, 900.0, 480.0, 480.0), (480.0, 270.0)); // landscape: width-bound
        assert_eq!(fit(900.0, 1600.0, 480.0, 480.0), (270.0, 480.0)); // portrait: height-bound
        assert_eq!(fit(100.0, 50.0, 480.0, 480.0), (480.0, 240.0)); // small sources scale up
        for (w, h) in [(1.0, 1000.0), (1000.0, 1.0), (333.0, 777.0)] {
            let (fw, fh) = fit(w, h, 400.0, 300.0);
            assert!(fw <= 400.0 + 1e-9 && fh <= 300.0 + 1e-9);
            assert!((fw / fh - w / h).abs() < 1e-9);
        }
    }
}
