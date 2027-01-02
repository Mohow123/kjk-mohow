//! The probes of `split_views`: the parts of the window, and the angle of a
//! view.

use super::*;
use sim::probe::check;

pub fn probes() -> sim::probe::Checks {
    vec![
        ("split_parts", parts()),
        ("split_line", line()),
        ("split_angle", angle()),
        ("split_menu_of_one", menu_of_one()),
        ("split_hud_corner", hud_corner()),
    ]
}

/// A menu of the first player that covers that player's world stops only
/// that player's view. The second player's view still draws, in its own
/// place, and has nothing of the first player's HUD. A setting that changes a
/// value on the scene's camera reaches it.
fn menu_of_one() -> Result<String, String> {
    use bevy::camera::SubCameraView;
    use bevy::ecs::system::RunSystemOnce;
    let mut world = World::new();
    let main = world
        .spawn((
            Camera3d::default(),
            FlyCamera::default(),
            Msaa::Off,
            UiComposite::new(Handle::default(), Handle::default()),
            RtGiEnabled,
        ))
        .id();
    let copy = world.spawn(SplitView(1)).id();
    let screen = world.spawn_empty().id();
    let mut drawn = Drawn {
        swapped: false,
        main,
        copies: vec![copy],
        screen,
        quads: Vec::new(),
        images: vec![Handle::default(); 2],
        places: Vec::new(),
        size: UVec2::new(1920, 539),
        grid: UVec2::new(1, 2),
        target: RenderTarget::default(),
        components: BTreeSet::new(),
        missing: Vec::new(),
    };
    copy_components(&mut world, &mut drawn, true);
    let hud = world.get::<UiComposite>(copy).is_some();
    let probes = world.get::<RtGiEnabled>(copy).is_some();
    world.entity_mut(main).insert(Msaa::Sample4);
    copy_components(&mut world, &mut drawn, true);
    let samples = world.get::<Msaa>(copy).copied();
    if let Some(mut camera) = world.get_mut::<Camera>(main) {
        camera.is_active = false;
        camera.sub_camera_view = Some(SubCameraView::default());
    }
    world.insert_resource(Split {
        views: 2,
        turn: 0.0,
        waited: 0,
        drawn: Some(drawn),
        refused: false,
        copying: 0,
    });
    world
        .run_system_once(follow)
        .map_err(|error| error.to_string())?;
    let camera = world.get::<Camera>(copy).ok_or("the copy has no camera")?;
    let (draws, moved) = (camera.is_active, camera.sub_camera_view.is_some());
    check(
        !hud && !probes && samples == Some(Msaa::Sample4) && draws && !moved,
        format!(
            "the second view has the first's HUD {hud}, works out the light probes {probes}, \
             samples {samples:?}; under the first's menu it draws {draws} and moved {moved}"
        ),
    )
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
    // Two players can change places. Three and four keep theirs.
    let places =
        |views, swapped| -> Vec<u32> { (0..views).map(|at| part(at, views, swapped)).collect() };
    if [places(2, false), places(2, true), places(4, true)]
        != [vec![0, 1], vec![1, 0], vec![0, 1, 2, 3]]
    {
        return Err("the players are not in their places".into());
    }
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

/// The fight HUD's own parts are as far from the left edge and the bottom
/// edge of each part of a 16:9 window as they are in a 4:3 window of one
/// player.
fn hud_corner() -> Result<String, String> {
    let moved = |width: f32, height: f32| {
        let to = crate::hud::corner_from_middle(Vec2::new(width, height));
        [to.x.round(), to.y.round()]
    };
    // Points of 640 by 480: (1707 by 480), (640 by 720) and (640 by 480).
    let seen = [
        moved(1280.0, 360.0),
        moved(640.0, 720.0),
        moved(640.0, 480.0),
    ];
    check(
        seen == [[-533.0, 0.0], [0.0, -120.0], [0.0, 0.0]],
        format!("stacked, beside and 4:3 moved by {seen:?}"),
    )
}
