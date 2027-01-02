//! KOTOR's HUD of a further player on this machine (splitscreen), laid out
//! for that player's part of the window and drawn into it.
//!
//! The same systems as the first player's fill what it shows
//! (`player_screens`). The HUD is composed from the player's own `Ui` at the
//! size of their part, so it stands where a window of that shape has it.
//! The player's HUD camera (`hud::Hud`) then draws it over their view.

use super::*;
use crate::hud::{FurtherCamera, Hud};
use crate::player_screens::Running;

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

/// The layers of the player's frame, as `step` lays out the first player's:
/// their open screens, and what is drawn over play.
pub(super) fn compose(
    mut ui: ResMut<Ui>,
    (drawn, mut kotor): (Res<Drawn>, ResMut<KotorHud>),
    cameras: Query<&Camera>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    time: Res<Time>,
) {
    // While one view fills the window, the player's camera rests, and so
    // does their HUD.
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
    let input = ui::input::UiInput {
        window,
        dt: time.delta_secs(),
        scale_factor: ui.scale_factor,
        ..ui::input::UiInput::default()
    };
    let corner = ui.corner_notices();
    let Ui {
        over,
        assets,
        vm,
        stack,
        scale_factor,
        settings_revision,
        hud_hidden,
        ..
    } = &mut *ui;
    let Some(files) = assets.as_mut() else {
        return;
    };
    // The campaign's colours, and what a mod's own layout reads, as `step`
    // has them for the first player.
    stack.palette = ui::paint::Palette::of_tokens(files.tokens(), files.game);
    if let Some(presented) = presented {
        let now = presented.0.current();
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
    let screens = stack.step(files, vm, &input).layers;
    let shown = (stack.screens().zip(stack.layouts()).zip(screens))
        .map(|((screen, layout), list)| ui::over_play::Shown {
            role: ui::over_play::LayerRole::Screen,
            screen: screen.0.to_string(),
            layout: layout.to_string(),
            list,
        })
        .collect();
    let state = ui::over_play::PlayState {
        talking: false,
        minigame: false,
        faded: false,
        hidden: *hud_hidden,
        photo: None,
        corner,
        clock: stack.clock(),
        floating: None,
    };
    let mut composed = ui::over_play::Composed::default();
    if let Some(mut frame) = drawing((assets, vm, stack), (*scale_factor, *settings_revision)) {
        composed = over.compose(&mut frame, window, state, shown);
    }
    if let Some(files) = assets.as_mut() {
        ui::draw::Textures::set_sizing(files, sizing);
    }
    kotor.0 = composed.hud;
    (ui.layers, ui.layer_roles) = (composed.layers.into_iter())
        .map(|shown| (shown.list, shown.role))
        .unzip();
}
