//! Real-time action combat views and HUD plugins for `kjk`.
//!
//! `game` never depends on this crate. `launcher` adds [`ActionHudPlugin`] when
//! the `combat-action` Cargo feature is enabled.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActionPickState, ActionWheelState, AimLock, HudShown, ModeGeneration, ModesPublished,
    OwnResources, PlayerPhase, SessionGen, SessionLifecycle, SessionTransition, UiStepped, fresh,
};

#[cfg(feature = "probes")]
pub mod aim_assist;
#[cfg(not(feature = "probes"))]
mod aim_assist;
mod aim_fx;
mod bar_hud;
mod bar_setup_view;
#[cfg(feature = "probes")]
pub mod bar_view;
#[cfg(not(feature = "probes"))]
mod bar_view;
#[cfg(feature = "probes")]
pub mod block_reticle_view;
#[cfg(not(feature = "probes"))]
mod block_reticle_view;
mod block_verdict;
#[cfg(feature = "probes")]
pub mod duel_view;
#[cfg(not(feature = "probes"))]
mod duel_view;
mod feat_view;
#[cfg(feature = "probes")]
pub mod grip_view;
#[cfg(not(feature = "probes"))]
mod grip_view;
#[cfg(feature = "probes")]
pub mod hitmarker_view;
#[cfg(not(feature = "probes"))]
mod hitmarker_view;
#[cfg(feature = "probes")]
pub mod lock_on;
#[cfg(not(feature = "probes"))]
mod lock_on;
#[cfg(feature = "probes")]
pub mod pick_view;
#[cfg(not(feature = "probes"))]
mod pick_view;
#[cfg(feature = "probes")]
pub mod reticle_view;
#[cfg(not(feature = "probes"))]
mod reticle_view;
#[cfg(feature = "probes")]
pub mod wheel_view;
#[cfg(not(feature = "probes"))]
mod wheel_view;

/// Registers real-time combat plugins that run in both full play sessions and
/// standalone sim sessions (`Scene::Sim`), matching `SimHostPlugin`.
pub struct ActionSimPlugin;

impl Plugin for ActionSimPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(aim_assist::AimAssistPlugin);
    }
}

/// Registers the real-time combat HUD and visual plugins for a play session.
pub struct ActionHudPlugin;

impl Plugin for ActionHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ActionSimPlugin,
            aim_fx::AimFxPlugin,
            lock_on::LockOnPlugin,
            duel_view::DuelViewPlugin,
            hitmarker_view::HitmarkerViewPlugin,
            block_reticle_view::BlockReticlePlugin,
            reticle_view::ReticleViewPlugin,
            grip_view::GripViewPlugin,
            feat_view::FeatViewPlugin,
            pick_view::PickViewPlugin,
            bar_view::BarViewPlugin,
            bar_hud::BarHudPlugin,
            wheel_view::WheelViewPlugin,
            bar_setup_view::BarSetupViewPlugin,
        ))
        .own_resource::<wheel_view::Wheel>(fresh)
        .own_resource::<ActionWheelState>(fresh)
        .own_resource::<pick_view::Picking>(fresh)
        .own_resource::<ActionPickState>(fresh)
        .own_resource::<lock_on::LockOn>(fresh)
        .further_systems(PlayerPhase::Input, further_input)
        .further_systems(PlayerPhase::Input, |schedule| {
            schedule.add_systems(
                lock_on::steer
                    .after(kjk_game::hud_api::Picked)
                    .before(kjk_game::hud_api::CameraSteered),
            );
        })
        .own_resource::<kjk_game::hud_api::ActionDuelBar>(fresh)
        .further_systems(PlayerPhase::Screens, further_hud)
        .own_resource::<block_verdict::Verdicts>(fresh)
        .own_resource::<kjk_game::hud_api::UiIntents>(fresh)
        .further_systems(PlayerPhase::View, further_view)
        .add_systems(
            Update,
            reset_action_hud_state
                .after(ModesPublished)
                .before(HudShown)
                .before(UiStepped)
                .before(wheel_view::show)
                .before(bar_setup_view::show),
        )
        .add_systems(
            SessionTransition,
            teardown_on_session_end.after(SessionLifecycle),
        );
    }
}

/// The systems of a further player that read their bar, their item keys and
/// their power wheel, in the order the first player's run in.
fn further_input(schedule: &mut Schedule) {
    schedule.add_systems(
        (
            reset_action_hud_state,
            wheel_view::steer,
            pick_view::pick,
            bar_view::use_bar,
            wheel_view::let_go,
        )
            .chain()
            .in_set(kjk_game::hud_api::BarUsed)
            .after(kjk_game::hud_api::Picked),
    );
}

/// The systems that fill a further player's Stamina bar, action bar and
/// power wheel, as the first player's are filled.
fn further_hud(schedule: &mut Schedule) {
    schedule.add_systems(
        (
            duel_view::own_bar.before(HudShown),
            bar_hud::show_bar.after(HudShown).before(UiStepped),
            wheel_view::show.before(UiStepped),
            bar_setup_view::show.before(UiStepped),
            hitmarker_view::show.before(UiStepped),
            block_reticle_view::show.before(UiStepped),
            feat_view::feat_choice,
            grip_view::switch_grip,
        )
            .run_if(kjk_game::hud_api::hud_installed),
    );
}

/// The systems that draw what follows a further player's camera: their
/// blaster's crosshair and the bars over their enemies.
fn further_view(schedule: &mut Schedule) {
    use kjk_game::hud_api::{PlayViewDrawn, TargetViewUpdated, UiFloated};
    schedule.add_systems((
        reticle_view::compute
            .after(PlayViewDrawn)
            .before(TargetViewUpdated),
        reticle_view::ease_shown
            .after(TargetViewUpdated)
            .before(UiFloated),
        duel_view::overhead
            .run_if(resource_exists::<kjk_game::hud_api::DuelOptions>)
            .after(TargetViewUpdated)
            .before(UiFloated),
    ));
}

/// Tears down real-time action HUD resources and spawned shell entities when
/// `SessionGen` advances on an in-process return to the main menu. It runs in
/// `SessionTransition`, before `Last`, because it despawns entities that
/// `Last` systems may otherwise have queued commands on.
fn teardown_on_session_end(world: &mut World, mut seen: Local<u64>) {
    let current = world.get_resource::<SessionGen>().map_or(0, |g| g.0);
    if current == *seen {
        return;
    }
    *seen = current;
    duel_view::uninstall(world);
    if let Some(mut r) = world.get_resource_mut::<block_verdict::Verdicts>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<lock_on::LockOn>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<pick_view::Picking>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<wheel_view::Wheel>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<AimLock>() {
        *r = Default::default();
    }
}

/// Resets `Wheel`, `Picking`, and their `hud_api` mirrors in the same frame
/// that `ModeGeneration` reports a combat mode switch or scene change.
fn reset_action_hud_state(
    mode_gen: Option<Res<ModeGeneration>>,
    mut wheel: Option<ResMut<wheel_view::Wheel>>,
    mut wheel_state: Option<ResMut<ActionWheelState>>,
    mut picking: Option<ResMut<pick_view::Picking>>,
    mut pick_state: Option<ResMut<ActionPickState>>,
) {
    let changed = mode_gen
        .as_deref()
        .is_some_and(|g| g.scene_changed || g.mode_changed);
    if !changed {
        return;
    }
    if let Some(wheel) = wheel.as_deref_mut() {
        *wheel = wheel_view::Wheel::default();
    }
    if let Some(state) = wheel_state.as_deref_mut() {
        *state = ActionWheelState::default();
    }
    if let Some(picking) = picking.as_deref_mut() {
        *picking = pick_view::Picking::default();
    }
    if let Some(state) = pick_state.as_deref_mut() {
        *state = ActionPickState::default();
    }
}

/// Headless Bevy probes verifying capability gates on `wheel_view::steer` and
/// `bar_view::use_bar` when Classic mode replaces `force.cast` and
/// `items.combat` (`approved_tests::phase5_9c_client_mode_reset`).
#[cfg(feature = "probes")]
pub fn mode_gate_probes() -> sim::probe::Checks {
    use std::sync::Arc;

    use kjk_game::hud_api::{
        Actions, ActiveModeCapabilities, BarUse, CombatModeIds, KeyAction, Outgoing, OwnSeat,
        PresentedSnapshot, SceneSwap,
    };
    use sim::Seat;
    use sim::hooks::{ModeCaps, SimModeSpec};

    const TEST_MOD: &str = "test.phase5_9c_mode";
    let full_spec = |mod_index: u16| SimModeSpec {
        mod_index,
        caps: ModeCaps::COMBAT_ACTION
            | ModeCaps::COMBAT_AI
            | ModeCaps::FORCE_CAST
            | ModeCaps::ITEMS_COMBAT
            | ModeCaps::KOTOR_HUD
            | ModeCaps::KOTOR_CONTROLS
            | ModeCaps::KOTOR_RIG
            | ModeCaps::FREE_CURSOR,
        ground_nav: true,
        switchable: true,
    };

    let make_snapshot = |active: Vec<u16>, mode_epoch: u32| -> sim::Snapshot {
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
            .expect("arena world");
        let mut snap = world.snapshot();
        snap.active_sim_modes = active;
        snap.mode_epoch = mode_epoch;
        snap
    };

    let mut checks: sim::probe::Checks = Vec::new();

    // wheel_view::steer refuses opening and clears state while force.cast is replaced.
    checks.push((
        "wheel_view::steer refuses opening and resets while force.cast is replaced",
        {
            let mut app = App::new();
            let mut ids = CombatModeIds::default();
            ids.0.insert(0, TEST_MOD.to_string());
            let caps = ActiveModeCapabilities::of(&[full_spec(0)], &[0], &ids);
            let mut actions = Actions::default();
            actions.set_held(KeyAction::Wheel, true);
            let wheel = wheel_view::Wheel::opened();
            app.insert_resource(caps)
                .insert_resource(actions)
                .insert_resource(wheel)
                .insert_resource(Time::<Real>::default())
                .add_message::<bevy::input::mouse::MouseWheel>()
                .add_systems(Update, wheel_view::steer);
            app.update();
            let open_after = app.world().resource::<wheel_view::Wheel>().open;
            sim::probe::check(!open_after, format!("wheel.open={open_after}"))
        },
    ));

    // bar_view::use_bar refuses powers under force.cast and items under items.combat.
    checks.push((
        "bar_view::use_bar refuses powers under force.cast and items under items.combat",
        {
            let mut app = App::new();
            let mut ids = CombatModeIds::default();
            ids.0.insert(0, TEST_MOD.to_string());
            let caps = ActiveModeCapabilities::of(&[full_spec(0)], &[0], &ids);
            let mut snap = make_snapshot(vec![0], 0);
            if let Some(sheet) = snap.entities[0].sheet.as_mut() {
                sheet.bar.put(0, sim::combat::bar::Content::Power(1));
                sheet.bar.put(
                    1,
                    sim::combat::bar::Content::Item(sim::combat::items::Shelf::Medpac),
                );
            }
            let mut actions = Actions::default();
            actions.set_held(KeyAction::Bar1, true);
            actions.set_pressed(KeyAction::Bar1);
            app.insert_resource(caps)
                .insert_resource(actions)
                .insert_resource(OwnSeat(Seat(0)))
                .insert_resource(SceneSwap {
                    generation: 1,
                    session_generation: 1,
                    cell_rev: 0,
                    body: None,
                    level: sim::Level::arena(),
                    scene: false,
                    resolver: None,
                })
                .insert_resource(PresentedSnapshot(
                    sim::Presented::shared(Arc::new(snap)),
                    Vec::new(),
                ))
                .insert_resource(Outgoing::default())
                .insert_resource(BarUse::default())
                .add_systems(Update, bar_view::use_bar);
            app.update();
            let power_buttons = app.world().resource::<BarUse>().buttons;
            let power_actions = app.world().resource::<Outgoing>().0.clone();

            {
                let mut actions = app.world_mut().resource_mut::<Actions>();
                *actions = Actions::default();
                actions.set_held(KeyAction::Bar2, true);
                actions.set_pressed(KeyAction::Bar2);
            }
            app.update();
            let item_buttons = app.world().resource::<BarUse>().buttons;
            let item_actions = app.world().resource::<Outgoing>().0.clone();

            sim::probe::check(
                power_buttons == 0
                    && power_actions.is_empty()
                    && item_buttons == 0
                    && item_actions.is_empty(),
                format!(
                    "power=({power_buttons}, {power_actions:?}) \
                     item=({item_buttons}, {item_actions:?})"
                ),
            )
        },
    ));

    // reset_action_hud_state clears Wheel, Picking, and their mirrors on mode and scene change.
    checks.push((
        "reset_action_hud_state clears Wheel, Picking, and mirrors on mode and scene change",
        {
            let dirty = |app: &mut App| {
                *app.world_mut().resource_mut::<wheel_view::Wheel>() = wheel_view::Wheel::opened();
                app.world_mut().resource_mut::<ActionWheelState>().open = true;
                app.world_mut().resource_mut::<pick_view::Picking>().say(
                    pick_view::LabelOn::Feat,
                    b"test".to_vec(),
                    1.0,
                );
                app.world_mut().resource_mut::<ActionPickState>().holding = true;
            };
            let clean = |app: &App| {
                !app.world().resource::<wheel_view::Wheel>().open
                    && !app.world().resource::<ActionWheelState>().open
                    && app
                        .world()
                        .resource::<pick_view::Picking>()
                        .label(1.0)
                        .is_none()
                    && !app.world().resource::<ActionPickState>().holding
            };

            let mut app = App::new();
            app.insert_resource(ModeGeneration::default())
                .insert_resource(wheel_view::Wheel::default())
                .insert_resource(ActionWheelState::default())
                .insert_resource(pick_view::Picking::default())
                .insert_resource(ActionPickState::default())
                .add_systems(Update, reset_action_hud_state);

            dirty(&mut app);
            app.world_mut()
                .resource_mut::<ModeGeneration>()
                .mode_changed = true;
            app.update();
            let on_mode = clean(&app);

            dirty(&mut app);
            {
                let mut mode_gen = app.world_mut().resource_mut::<ModeGeneration>();
                mode_gen.mode_changed = false;
                mode_gen.scene_changed = true;
            }
            app.update();
            let on_scene = clean(&app);

            sim::probe::check(
                on_mode && on_scene,
                format!("on_mode={on_mode} on_scene={on_scene}"),
            )
        },
    ));

    checks
}

/// The power wheels of two players on one machine, over one world in which
/// both have a character (`kjk sim probes --only "split wheels"`). Each
/// opens by its own player's key alone, follows its own player's stick and
/// closes by itself. A power on the second player's bar goes into their
/// own `BarUse`.
#[cfg(feature = "probes")]
pub fn further_wheel_probes() -> sim::probe::Checks {
    vec![("split_wheels_apart", wheels_apart())]
}

#[cfg(feature = "probes")]
fn wheels_apart() -> Result<String, String> {
    use std::sync::Arc;

    use kjk_game::hud_api::{
        Actions, BarUse, KeyAction, Outgoing, OwnSeat, PresentedSnapshot, SceneSwap,
    };
    use kjk_game::play_view::further::FurtherSeats;
    use kjk_game::player_screens::{PlayerScreensPlugin, kept};

    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let mut world = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?;
    let mut app = App::new();
    app.add_plugins(PlayerScreensPlugin)
        .insert_resource(SceneSwap {
            generation: 1,
            session_generation: 1,
            cell_rev: 0,
            body: None,
            level: sim::Level::arena(),
            scene: false,
            resolver: None,
        })
        .insert_resource(PresentedSnapshot(
            sim::Presented::shared(Arc::new(world.snapshot())),
            Vec::new(),
        ))
        .insert_resource(OwnSeat(sim::Seat(0)))
        .insert_resource(FurtherSeats(vec![Some(sim::Seat(1))]))
        .insert_resource(Time::<Real>::default())
        .init_resource::<kjk_game::split_input::Seats>()
        .init_resource::<Actions>()
        .init_resource::<Outgoing>()
        .init_resource::<BarUse>()
        .init_resource::<ModeGeneration>()
        .init_resource::<wheel_view::Wheel>()
        .init_resource::<ActionWheelState>()
        .init_resource::<pick_view::Picking>()
        .init_resource::<ActionPickState>()
        .add_message::<bevy::input::mouse::MouseWheel>()
        .own_resource::<wheel_view::Wheel>(fresh)
        .own_resource::<ActionWheelState>(fresh)
        .own_resource::<pick_view::Picking>(fresh)
        .own_resource::<ActionPickState>(fresh)
        .further_systems(PlayerPhase::Input, further_input)
        .add_systems(
            PreUpdate,
            wheel_view::steer.before(kjk_game::hud_api::PadSampled),
        );
    let holding = |held: bool, aim: Vec2| {
        let mut actions = Actions::default();
        actions.set_held(KeyAction::Wheel, held);
        actions.aim = aim;
        actions
    };
    let wheel = |world: &World| {
        let wheel = world.resource::<wheel_view::Wheel>();
        (wheel.open, wheel.pointing())
    };
    app.update();
    let mut seen = Vec::new();
    for (first, second) in [
        ((true, Vec2::X), (false, Vec2::ZERO)),
        ((true, Vec2::X), (true, Vec2::NEG_X)),
        ((false, Vec2::ZERO), (true, Vec2::NEG_X)),
        ((false, Vec2::ZERO), (false, Vec2::ZERO)),
    ] {
        *app.world_mut().resource_mut::<Actions>() = holding(first.0, first.1);
        kept(app.world_mut(), 1, |own| {
            own.insert_resource(holding(second.0, second.1));
        });
        // Opened in the first frame, pointed in the next.
        app.update();
        app.update();
        let other = kept(app.world_mut(), 1, |own| wheel(own));
        seen.push((wheel(app.world()), other.unwrap_or_default()));
    }
    let open: Vec<(bool, bool)> = (seen.iter())
        .map(|(first, second)| (first.0, second.0))
        .collect();
    let apart = seen[1].0.1.x > 0.0 && seen[1].1.1.x < 0.0;
    sim::probe::check(
        open == [(true, false), (true, true), (false, true), (false, false)] && apart,
        format!("open {open:?}, pointing {:?}", seen[1]),
    )
}
