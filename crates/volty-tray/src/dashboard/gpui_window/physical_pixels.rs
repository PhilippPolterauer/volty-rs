use gpui::Pixels;

/// Align a logical coordinate to the nearest physical pixel edge.
pub(super) fn snap_edge(coordinate: Pixels, scale: f32) -> Pixels {
    (coordinate * scale).round() / scale
}

/// Keep positive strokes visible while rounding their thickness to whole physical pixels.
pub(super) fn snap_stroke_width(width: Pixels, scale: f32) -> Pixels {
    if width > Pixels::ZERO {
        snap_edge(width, scale).max(gpui::px(1.) / scale)
    } else {
        Pixels::ZERO
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    #[test]
    fn aligns_paint_geometry_at_common_windows_scale_factors() {
        for (scale, edge, rule, accent) in [
            (1., 7., 1., 2.),
            (1.25, 9., 1., 3.),
            (1.5, 11., 2., 3.),
            (2., 15., 2., 4.),
        ] {
            for (aligned, physical) in [
                (snap_edge(px(7.4), scale), edge),
                (snap_edge(px(-7.4), scale), -edge),
                (snap_stroke_width(px(1.), scale), rule),
                (snap_stroke_width(px(2.), scale), accent),
                (snap_stroke_width(px(0.1), scale), 1.),
                (snap_stroke_width(Pixels::ZERO, scale), 0.),
            ] {
                assert!(
                    (f32::from(aligned) * scale - physical).abs() < 0.00001,
                    "expected {physical} physical pixels at scale {scale}, got {aligned:?}"
                );
            }
        }
    }
}
