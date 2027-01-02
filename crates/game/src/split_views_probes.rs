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
        ("split_terminal_part", terminal_part()),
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
        parts: vec![0, 1],
        main,
        copies: vec![copy],
        screen,
        quads: Vec::new(),
        images: vec![Handle::default(); 2],
        places: Vec::new(),
        whole: UVec2::new(1920, 1080),
        scale: Some(1.25),
        areas: Layout::Stacked.areas(UVec2::new(1920, 1080), 2),
        layout: Layout::Stacked,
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
    let angle = 0.5;
    world.insert_resource(crate::play_view::further::FurtherShots(vec![Some(
        crate::play_view::further::FurtherShot {
            fov: f32::to_degrees(angle),
            ..crate::play_view::further::FurtherShot::still()
        },
    )]));
    world
        .run_system_once(follow)
        .map_err(|error| error.to_string())?;
    let camera = world.get::<Camera>(copy).ok_or("the copy has no camera")?;
    let (draws, moved) = (camera.is_active, camera.sub_camera_view.is_some());
    // The picture is drawn through the second player's own lens, at the
    // window's scale.
    let lens = world
        .get::<Projection>(copy)
        .ok_or("the copy has no lens")?;
    let clip = camera.computed.clip_from_view;
    let own_lens = clip == lens.get_clip_from_view()
        && (clip.y_axis.y - 1.0 / (angle / 2.0).tan()).abs() < 0.01
        && camera.target_scaling_factor() == Some(1.25);
    check(
        own_lens && !hud && !probes && samples == Some(Msaa::Sample4) && draws && !moved,
        format!(
            "the second view has the first's HUD {hud}, works out the light probes {probes}, \
             samples {samples:?}, its own lens {own_lens}; under the first's menu it draws {draws} and moved {moved}"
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

/// Every layout's parts stay on the window, are exactly the size of their
/// images, and are apart by the line's thickness.
fn parts() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    // The players have the parts that the settings say. An arrangement that
    // no page sets is the usual one.
    let places = |players, text| ui::screens::places::of(players, Some(text));
    let given = [places(2, "21"), places(3, "132"), places(4, "4231")];
    let refused = [places(2, "13"), places(3, "143"), places(4, "1123")];
    if given != [vec![1, 0], vec![0, 2, 1], vec![3, 1, 2, 0]]
        || refused != [vec![0, 1], vec![0, 1, 2], vec![0, 1, 2, 3]]
    {
        return Err(format!("given {given:?}, refused {refused:?}"));
    }
    for screen in SCREENS {
        for layout in [
            Layout::Stacked,
            Layout::Beside,
            Layout::WideTop,
            Layout::ThreeEqual,
            Layout::Quarters,
        ] {
            let gap = gap(screen);
            let areas = layout.areas(screen, gap);
            let parts: Vec<[f32; 4]> = (areas.iter())
                .map(|area| edges(place(*area, screen), screen))
                .collect();
            for (at, [left, top, right, bottom]) in parts.iter().copied().enumerate() {
                let fits = left >= -0.01
                    && top >= -0.01
                    && right <= screen.x as f32 + 0.01
                    && bottom <= screen.y as f32 + 0.01;
                let size = areas[at].size().as_vec2();
                let sized =
                    (right - left - size.x).abs() < 0.01 && (bottom - top - size.y).abs() < 0.01;
                let apart = parts[..at].iter().all(|other| {
                    let across = (left - other[2]).max(other[0] - right);
                    let down = (top - other[3]).max(other[1] - bottom);
                    // An odd pixel goes to the line.
                    (-0.01..1.01).contains(&(across.max(down) - gap as f32))
                });
                if !(fits && sized && apart) {
                    wrong.push((screen, layout, at));
                }
            }
            if screen == SCREENS[0] {
                seen.push((layout, areas));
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
    let above = across(fov_of(WHOLE_FOV, Layout::Stacked.shape(1)), 32.0 / 9.0);
    let beside = across(fov_of(WHOLE_FOV, Layout::Beside.shape(0)), 8.0 / 9.0);
    let plain = across(WHOLE_FOV, 8.0 / 9.0);
    let quarter = fov_of(WHOLE_FOV, Layout::WideTop.shape(1));
    let one = fov_of(WHOLE_FOV, Layout::WideTop.shape(0));
    check(
        above > whole
            && above < 120.0
            && beside > plain + 10.0
            && quarter == WHOLE_FOV
            && one == fov_of(WHOLE_FOV, Shape::Wide),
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
    // Points of 640 by 480: (1707 by 480), (600 by 675) and (640 by 480).
    let seen = [
        moved(1280.0, 360.0),
        moved(640.0, 720.0),
        moved(640.0, 480.0),
    ];
    check(
        seen == [[-533.0, 0.0], [20.0, -97.0], [0.0, 0.0]],
        format!("stacked, beside and 4:3 moved by {seen:?}"),
    )
}

/// A conversation of the second player fills the window. A computer's screen
/// that the simulation keeps in its user's part does not.
fn terminal_part() -> Result<String, String> {
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let quiet = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?
        .snapshot();
    let second = quiet
        .body(sim::Seat(1))
        .ok_or("the second player has no body")?;
    let fills = |party: Option<bool>| {
        let mut snapshot = quiet.clone();
        let talk = party.map(|party| sim::script::dialogue::Conversation {
            party,
            ..crate::combat_modes::probe_talk(second.id.0)
        });
        snapshot.talk.conversations.extend(talk);
        let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
        let mut world = World::new();
        world.insert_resource(crate::sim_host::PresentedSnapshot(presented, Vec::new()));
        world.insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)));
        world.insert_resource(crate::play_view::further::FurtherSeats(vec![Some(
            sim::Seat(1),
        )]));
        whole(&world)
    };
    let seen = [None, Some(true), Some(false)].map(fills);
    check(
        seen == [false, true, false],
        format!(
            "one view in play, in the second player's conversation, and at their computer in \
             their own part: {seen:?}"
        ),
    )
}
