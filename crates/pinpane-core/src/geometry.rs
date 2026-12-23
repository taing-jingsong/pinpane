//! Platform-independent geometry (plan §6, §11.1). Coordinate mapping is added with interaction.

/// Largest size with the aspect ratio of `width`×`height` that fits in `max_width`×`max_height`.
/// Inputs must be positive.
pub fn fit(width: f64, height: f64, max_width: f64, max_height: f64) -> (f64, f64) {
    let scale = (max_width / width).min(max_height / height);
    (width * scale, height * scale)
}

/// Where a window at `x`,`y` (size `w`×`h`) moves to if an edge is within `threshold` of the
/// same edge of `area`; same coordinate system for both. Snaps each axis on its own, so a window
/// near a corner goes into the corner.
pub fn snap(x: f64, y: f64, w: f64, h: f64, area: &crate::Rect, threshold: f64) -> (f64, f64) {
    let axis = |pos: f64, size: f64, start: f64, len: f64| {
        if (pos - start).abs() <= threshold {
            start
        } else if (pos + size - (start + len)).abs() <= threshold {
            start + len - size
        } else {
            pos
        }
    };
    (
        axis(x, w, area.x, area.width),
        axis(y, h, area.y, area.height),
    )
}

/// Where a bubble at `x`,`y` (size `w`×`h`) docks: flush to the nearer side of `area`, kept
/// inside it vertically.
pub fn dock_to_side(x: f64, y: f64, w: f64, h: f64, area: &crate::Rect) -> (f64, f64) {
    let left = x + w / 2.0 < area.x + area.width / 2.0;
    let x = if left {
        area.x
    } else {
        area.x + area.width - w
    };
    (x, y.min(area.y + area.height - h).max(area.y))
}

#[cfg(test)]
mod tests {
    use super::{dock_to_side, fit, snap};

    #[test]
    fn dock_goes_to_nearer_side_and_stays_inside() {
        let area = crate::Rect {
            x: 0.0,
            y: 25.0,
            width: 1000.0,
            height: 800.0,
        };
        assert_eq!(dock_to_side(300.0, 400.0, 56.0, 56.0, &area), (0.0, 400.0));
        assert_eq!(
            dock_to_side(600.0, 400.0, 56.0, 56.0, &area),
            (944.0, 400.0)
        );
        assert_eq!(
            dock_to_side(600.0, 900.0, 56.0, 56.0, &area),
            (944.0, 769.0)
        ); // above
        assert_eq!(dock_to_side(-80.0, 0.0, 56.0, 56.0, &area), (0.0, 25.0)); // below, offscreen
    }

    #[test]
    fn snap_pulls_near_edges_only() {
        let area = crate::Rect {
            x: 0.0,
            y: 25.0,
            width: 1000.0,
            height: 800.0,
        };
        assert_eq!(snap(12.0, 400.0, 200.0, 100.0, &area, 20.0), (0.0, 400.0)); // left
        assert_eq!(
            snap(785.0, 400.0, 200.0, 100.0, &area, 20.0),
            (800.0, 400.0)
        ); // right
        assert_eq!(snap(790.0, 30.0, 200.0, 100.0, &area, 20.0), (800.0, 25.0)); // corner
        assert_eq!(
            snap(400.0, 400.0, 200.0, 100.0, &area, 20.0),
            (400.0, 400.0)
        ); // middle
        assert_eq!(snap(-15.0, 400.0, 200.0, 100.0, &area, 20.0), (0.0, 400.0)); // past the edge
    }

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
