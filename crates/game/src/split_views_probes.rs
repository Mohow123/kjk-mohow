//! The probes of `split_views`: the parts of the window, and the angle of a
//! view.

use super::*;
use sim::probe::check;

pub fn probes() -> sim::probe::Checks {
    vec![
        ("split_parts", parts()),
        ("split_line", line()),
        ("split_angle", angle()),
    ]
}

/// The windows the parts are checked on: Full HD, a Steam Deck's, 4:3, one
/// with an odd number of rows, and a 4K one.
const SCREENS: [UVec2; 5] = [
    UVec2::new(1920, 1080),
    UVec2::new(1280, 800),
    UVec2::new(1024, 768),
    UVec2::new(1366, 767),
    UVec2::new(3840, 2160),
];

/// A part's left, top, right and bottom edge in pixels.
fn edges(at: Vec4, screen: UVec2) -> [f32; 4] {
    let (w, h) = (screen.x as f32, screen.y as f32);
    [
        (at.x - at.z + 1.0) / 2.0 * w,
        (1.0 - at.y - at.w) / 2.0 * h,
        (at.x + at.z + 1.0) / 2.0 * w,
        (1.0 - at.y + at.w) / 2.0 * h,
    ]
}

/// Every layout's parts stay on the window, have the same size, which is
/// that of their images, and are apart by the line's thickness.
fn parts() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    for screen in SCREENS {
        for (views, beside) in [(2, false), (2, true), (3, false), (4, false)] {
            let (grid, gap) = (grid(views, beside), gap(screen));
            let size = view_size(screen, grid, gap).as_vec2();
            let parts: Vec<[f32; 4]> = (0..views)
                .map(|at| edges(place(at, grid, screen, gap), screen))
                .collect();
            for (at, [left, top, right, bottom]) in parts.iter().copied().enumerate() {
                let fits = left >= -0.01
                    && top >= -0.01
                    && right <= screen.x as f32 + 0.01
                    && bottom <= screen.y as f32 + 0.01;
                // An odd number of pixels leaves half a pixel for each part.
                let sized =
                    (right - left - size.x).abs() < 1.0 && (bottom - top - size.y).abs() < 1.0;
                let apart = parts[..at].iter().all(|other| {
                    let across = (left - other[2]).max(other[0] - right);
                    let down = (top - other[3]).max(other[1] - bottom);
                    (across.max(down) - gap as f32).abs() < 0.01
                });
                if !(fits && sized && apart) {
                    wrong.push((screen, views, beside, at));
                }
            }
            if screen == SCREENS[0] {
                seen.push((views, size));
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("on 1920x1080 {seen:?}; wrong {wrong:?}"),
    )
}

/// The line is 2 pixels thick on a window 1080 pixels high, and takes the
/// same number of pixels from both halves on every window.
fn line() -> Result<String, String> {
    let thick: Vec<u32> = SCREENS.iter().map(|screen| gap(*screen)).collect();
    check(
        thick[0] == 2 && thick.iter().all(|gap| gap % 2 == 0 && *gap > 1),
        format!("thickness {thick:?}"),
    )
}

/// A half above another sees further to the sides than one view that fills
/// the window, without the stretched sides its angle would have. A half
/// beside another keeps a wider view than the window's angle would leave it.
fn angle() -> Result<String, String> {
    let across = |tall: f32, shape: f32| {
        (2.0 * ((tall.to_radians() / 2.0).tan() * shape).atan()).to_degrees()
    };
    let whole = across(WHOLE_FOV, 16.0 / 9.0);
    let above = across(fov_of(WHOLE_FOV, 2, false), 32.0 / 9.0);
    let beside = across(fov_of(WHOLE_FOV, 2, true), 8.0 / 9.0);
    let plain = across(WHOLE_FOV, 8.0 / 9.0);
    let quarter = fov_of(WHOLE_FOV, 4, false);
    let one = fov_of(WHOLE_FOV, 1, false);
    check(
        above > whole
            && above < 120.0
            && beside > plain + 10.0
            && (quarter, one) == (WHOLE_FOV, WHOLE_FOV),
        format!(
            "across: one view {whole:.0}, a half above {above:.0}, a half beside {beside:.0} \
             (unchanged {plain:.0})"
        ),
    )
}
