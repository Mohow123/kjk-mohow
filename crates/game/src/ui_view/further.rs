//! KOTOR's HUD and the menus of a further player on this machine (splitscreen), laid out
//! for that player's part of the window and drawn into it.
//!
//! The same systems as the first player's fill what it shows
//! (`player_screens`). The HUD is composed from the player's own `Ui` at the
//! size of their part, so it stands where a window of that shape has it.
//! The player's HUD camera (`hud::Hud`) then draws it over their view.

use super::*;
use crate::hud::{FurtherCamera, Hud};
use crate::player_screens::Running;
use crate::split_input::OwnMenu;

/// The first of the layers of the further players' screens, one for each.
/// The layers of the fight HUD's parts are before them (`hud::parts_layer`).
const FURTHER_LAYER: usize = crate::gui_scene::END_LAYER + 3;

/// The player's interface is as their settings are.
pub(super) fn own_settings(
    settings: Option<Res<crate::settings::Settings>>,
    running: Res<Running>,
    mut ui: ResMut<Ui>,
    duel: Option<ResMut<crate::settings::DuelOptions>>,
) {
    if let Some(settings) = settings
        && (settings.is_changed() || ui.vm.settings.is_empty())
    {
        let settings = settings.of_player(running.0);
        settings.shown(&mut ui);
        if let Some(mut duel) = duel {
            *duel = settings.duel();
        }
    }
}

/// Takes away what shows a further player's screens, whose own resources are
/// in `own`. Their cameras go with the HUD (`hud::uninstall`).
pub(crate) fn forget(own: &mut World, world: &mut World) {
    if let Some(drawn) = own.remove_resource::<Drawn>() {
        for run in drawn.runs {
            world.despawn(run.entity);
        }
    }
}

/// The image the player's screens are drawn into, and the camera that draws
/// it. The player's HUD camera lays that image over their view. Both are
/// made again when the HUD's camera is (`hud::spawn_further`).
pub(super) fn make(
    mut commands: Commands,
    hud: Option<Res<Hud>>,
    running: Res<Running>,
    mut drawn: ResMut<Drawn>,
    mut images: ResMut<Assets<Image>>,
    cameras: Query<(), With<FurtherCamera>>,
) {
    let Some(camera) = (hud.map(|hud| hud.camera())).filter(|&camera| cameras.contains(camera))
    else {
        return;
    };
    if drawn.camera == Some(camera) {
        return;
    }
    let old = std::mem::take(&mut *drawn);
    let screens = old.screens.map(|(screens, ..)| screens);
    for entity in screens
        .into_iter()
        .chain(old.runs.iter().map(|run| run.entity))
    {
        commands.entity(entity).try_despawn();
    }
    drawn.layer = FURTHER_LAYER + running.0 - 1;
    let (screens, image, previous) = screens_camera(&mut commands, &mut images, drawn.layer);
    commands.entity(screens).insert(FurtherCamera);
    (commands.entity(camera)).insert(UiComposite::new(image.clone(), previous.clone()));
    drawn.camera = Some(camera);
    drawn.screens = Some((screens, image, previous));
    drawn.fresh = REDRAWN;
}

/// What the console asks of the further players' screens (`ui player 2 open
/// inventory`), each for the player at that place.
#[derive(Resource, Default)]
pub(super) struct Requests(pub(super) Vec<(usize, Vec<String>)>);

pub(super) fn requests(running: Res<Running>, mut asked: ResMut<Requests>, mut ui: ResMut<Ui>) {
    asked.0.retain(|(at, request)| {
        if *at != running.0 {
            return true;
        }
        if !screen_request(&mut ui, request) {
            warn!(target: "console", "ui player {}: {request:?} is not a request a further player's screens take", at + 1);
        }
        false
    });
}

/// The player's screens, moved by their own devices, and the layers of their
/// frame, as `step` has them for the first player.
pub(super) fn compose(
    (mut ui, mut menu): (ResMut<Ui>, ResMut<OwnMenu>),
    (drawn, mut kotor): (Res<Drawn>, ResMut<KotorHud>),
    cameras: Query<&Camera>,
    (windows, parts): (
        Query<&Window, With<PrimaryWindow>>,
        Option<Res<crate::split_views::Parts>>,
    ),
    running: Res<Running>,
    (presented, replies): (
        Option<Res<crate::sim_host::PresentedSnapshot>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
    ),
    (actions, screens): (Option<Res<crate::pad::Actions>>, Option<Res<InGameScreens>>),
    (mut intents, mut open): (ResMut<UiIntents>, ResMut<UiOpen>),
    heard: Option<ResMut<crate::ui_sounds::Heard>>,
    time: Res<Time>,
    mut last_pointer: Local<Option<Vec2>>,
) {
    let mut input = std::mem::take(&mut menu.input);
    // While one view fills the window, the player's camera rests, and so
    // do their HUD and their screens.
    let Some((size, pixels)) = (drawn.camera)
        .and_then(|camera| cameras.get(camera).ok())
        .filter(|camera| camera.is_active)
        .and_then(|camera| {
            Some((
                camera.logical_viewport_size()?,
                camera.physical_viewport_size()?,
            ))
        })
        .filter(|(size, _)| size.x >= 1.0 && size.y >= 1.0)
    else {
        return;
    };
    let ui = &mut *ui;
    ui.scale_factor = pixels.x as f32 / size.x;
    let window = (size.x, size.y);
    input.window = window;
    input.dt = time.delta_secs();
    input.scale_factor = ui.scale_factor;
    if menu.keys {
        let pointer =
            crate::split_views::pointer(windows.iter().next(), parts.as_deref(), running.0);
        input.moved = pointer.is_some() && pointer != *last_pointer;
        *last_pointer = pointer;
        input.pointer = pointer.map(|at| at.to_array());
    }
    console_input(
        &std::mem::take(&mut ui.scripted),
        &mut input,
        (&mut ui.scripted_hold, &mut ui.scripted_turn),
    );
    play_keys(ui, &mut input, actions.as_deref(), screens.as_deref());
    open.0 = ui.stack.is_open();
    ui.stack.veil_world = true;
    let Some(files) = ui.assets.as_mut() else {
        return;
    };
    // The campaign's colours, and what a mod's own layout reads, as `step`
    // has them for the first player.
    ui.stack.palette = ui::paint::Palette::of_tokens(files.tokens(), files.game);
    if let Some(presented) = presented {
        let now = presented.0.current();
        let vm = &mut ui.vm;
        vm.bus.populate_core(
            vm.hud.as_ref(),
            vm.target.as_ref(),
            now.in_combat,
            now.paused_by.is_some(),
        );
    }
    // The size of text, which the step leaves in the shared files, is the
    // first player's again afterwards.
    let sizing = ui::draw::Textures::sizing(files);
    let frame = ui.stack.step(files, &ui.vm, &input);
    for why in &frame.refusals {
        debug!(target: "ui", "refused: {why}");
    }
    if let Some(mut heard) = heard {
        heard.0.extend(frame.sounds.iter().copied());
    }
    for intent in frame.intents {
        match intent {
            Intent::View(member) => ui.vm.viewed = member,
            other => intents.0.push(other),
        }
    }
    let talking = replies.is_some_and(|replies| replies.active);
    let composed = over_play(
        ui,
        (frame.layers, frame.over),
        window,
        [talking, false, false],
        false,
    );
    if let Some(files) = ui.assets.as_mut() {
        ui::draw::Textures::set_sizing(files, sizing);
    }
    kotor.0 = composed.hud;
    open.0 = ui.stack.is_open();
    (ui.layers, ui.layer_roles) = (composed.layers.into_iter())
        .map(|shown| (shown.list, shown.role))
        .unzip();
}

/// In `app`, each further player's own devices move their screens, as if they
/// were drawn to a part of 640 by 400 pixels. The screens have no layouts.
#[cfg(feature = "probes")]
pub(crate) fn screens_probe(app: &mut App) {
    let info = bevy::camera::RenderTargetInfo {
        physical_size: UVec2::new(640, 400),
        scale_factor: 1.0,
    };
    let camera = Camera {
        computed: bevy::camera::ComputedCameraValues {
            target_info: Some(info),
            ..default()
        },
        ..default()
    };
    app.world_mut().spawn((camera, FurtherCamera));
    fn drawn_to(mut drawn: ResMut<Drawn>, camera: Single<Entity, With<FurtherCamera>>) {
        drawn.camera = Some(*camera);
    }
    app.init_resource::<Drawn>()
        .init_resource::<KotorHud>()
        .own_resource::<Drawn>(fresh)
        .own_resource::<KotorHud>(fresh);
    app.further_systems(Phase::View, |schedule| {
        schedule.add_systems((drawn_to, unclaimed, compose).chain());
    });
}
