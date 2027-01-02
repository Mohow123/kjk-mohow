//! The HUD, the power wheel and the menus of the further players on this
//! machine (splitscreen).
//!
//! The systems that draw the first player's HUD and read their wheel run
//! once more for each further player. They read the same world, and the
//! resources that are one player's own are that player's while they run
//! (`OwnResources::own_resource`): what they press, which seat they have,
//! their wheel, their interface. The player's own world keeps those
//! resources for the rest of the frame (`split_input`), and the first
//! player's are back in their place when the next system of the game runs.
//!
//! A further player's systems are in schedules of their own
//! (`FurtherPlayer`), so each has its own locals and reads each message
//! once. A plugin adds them with `OwnResources::further_systems`, next to
//! the same systems for the first player.

use std::collections::BTreeMap;

use bevy::ecs::change_detection::Tick;
use bevy::ecs::component::Mutable;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseMotion, MouseWheel};
use bevy::prelude::*;

use crate::hud_api::BarUse;
use crate::input_devices::Reading;
use crate::loot::Outgoing;
use crate::pad::{Actions, ModActions, PadFeel, PadMap, PadPresses};
use crate::play_view::further::FurtherSeats;
use crate::scene_view::SceneCamera;
use crate::scripted_input::ScriptedPlayInput;
use crate::settings::{KeyMap, MouseFeel};
use crate::sim_host::{OwnSeat, SelectedPower};
use crate::split_input::Seats;
use crate::split_views::{CopiesPlaced, PlayerScreen, SplitView};
use crate::target_view::Targeted;
use crate::ui_composite::UiComposite;
use crate::ui_view::Ui;

/// When in the frame a further player's systems run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Phase {
    /// In `PreUpdate`, once everybody's buttons are read and before the
    /// simulation takes them.
    Input,
    /// In `Update`, after the first player's interface: what the player's
    /// HUD says is worked out.
    Screens,
    /// In `PostUpdate`, once everybody's cameras stand where they draw from:
    /// what the player looks at, and then the drawing of their HUD.
    View,
}

/// The schedule of player `.1` (1 is the second) at `.0`.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FurtherPlayer(pub Phase, pub usize);

/// A further player's systems run now, and whose: 1 for the second player.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running(pub usize);

/// The systems of `Phase` that run after the further players' belong here.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FurtherPlayersRun(pub Phase);

/// One kind of resource that each player has one of.
struct Own {
    kind: std::any::TypeId,
    /// Puts the player's in the place of the first player's. Says when the
    /// first player's last changed, where there is one.
    swap_in: Box<dyn Fn(&mut World, &mut World) -> Option<Tick> + Send + Sync>,
    swap_out: fn(&mut World, &mut World, Tick),
}

/// What the further players' systems are and what is each player's own.
#[derive(Resource, Default)]
struct Registered {
    own: Vec<Own>,
    systems: Vec<(Phase, fn(&mut Schedule))>,
    /// Which schedules are made (`FurtherPlayer`).
    made: Vec<(Phase, usize)>,
    /// The worlds of players with no input of their own, who play a script.
    scripted: BTreeMap<usize, World>,
}

/// The player's `R` is in the game's world from here on. Every system reads
/// it as changed, since it is not the one it read last.
fn swap_in<R: Resource<Mutability = Mutable>>(
    own: &mut World,
    world: &mut World,
    make: fn(&World) -> R,
) -> Option<Tick> {
    world.get_resource::<R>()?;
    if !own.contains_resource::<R>() {
        let made = make(world);
        own.insert_resource(made);
    }
    let (mut mine, mut theirs) = (own.get_resource_mut::<R>()?, world.get_resource_mut::<R>()?);
    let changed = theirs.last_changed();
    std::mem::swap(
        mine.bypass_change_detection(),
        theirs.bypass_change_detection(),
    );
    theirs.set_changed();
    Some(changed)
}

/// The first player's `R` is back, and last changed when it did before.
fn swap_out<R: Resource<Mutability = Mutable>>(own: &mut World, world: &mut World, changed: Tick) {
    if !world.contains_resource::<R>() {
        // One of the player's systems took theirs away.
        if let Some(first) = own.remove_resource::<R>() {
            world.insert_resource(first);
        }
        return;
    }
    let (Some(mut mine), Some(mut theirs)) =
        (own.get_resource_mut::<R>(), world.get_resource_mut::<R>())
    else {
        return;
    };
    std::mem::swap(
        mine.bypass_change_detection(),
        theirs.bypass_change_detection(),
    );
    theirs.set_last_changed(changed);
}

/// What a plugin says of the players on one machine.
pub trait OwnResources {
    /// Each further player has an `R` of their own, which `make` makes the
    /// first time. A world without the resource stays without it.
    fn own_resource<R: Resource<Mutability = Mutable>>(
        &mut self,
        make: fn(&World) -> R,
    ) -> &mut Self;

    /// The systems that `add` puts into a schedule run for each further
    /// player at `phase`.
    fn further_systems(&mut self, phase: Phase, add: fn(&mut Schedule)) -> &mut Self;
}

impl OwnResources for App {
    fn own_resource<R: Resource<Mutability = Mutable>>(
        &mut self,
        make: fn(&World) -> R,
    ) -> &mut App {
        let mut registered = self.world_mut().get_resource_or_init::<Registered>();
        // A second swap of one resource would put the first player's back.
        let kind = std::any::TypeId::of::<R>();
        if registered.own.iter().any(|own| own.kind == kind) {
            return self;
        }
        registered.own.push(Own {
            kind,
            swap_in: Box::new(move |own, world| swap_in::<R>(own, world, make)),
            swap_out: swap_out::<R>,
        });
        self
    }

    fn further_systems(&mut self, phase: Phase, add: fn(&mut Schedule)) -> &mut App {
        let mut registered = self.world_mut().get_resource_or_init::<Registered>();
        registered.systems.push((phase, add));
        self
    }
}

/// The game's interface files, which are read once, go from one player's
/// `Ui` to the other's. Called a second time, it puts them back.
fn lend_assets(own: &mut World, world: &mut World) {
    if let (Some(mut kept), Some(mut drawn)) =
        (own.get_resource_mut::<Ui>(), world.get_resource_mut::<Ui>())
    {
        std::mem::swap(
            &mut kept.bypass_change_detection().assets,
            &mut drawn.bypass_change_detection().assets,
        );
    }
}

/// What a player presses, where it goes and the seat they press it for.
fn devices() -> [std::any::TypeId; 7] {
    use std::any::TypeId;
    [
        TypeId::of::<PadPresses>(),
        TypeId::of::<KeyMap>(),
        TypeId::of::<ButtonInput<KeyCode>>(),
        TypeId::of::<ButtonInput<MouseButton>>(),
        TypeId::of::<Messages<MouseWheel>>(),
        TypeId::of::<OwnSeat>(),
        TypeId::of::<Outgoing>(),
    ]
}

/// Runs `f` with the devices of further player `at` in the place of the
/// first player's. The interface stays the first player's. Does nothing for a
/// player with no devices here.
pub(crate) fn with_devices(world: &mut World, at: usize, f: impl FnOnce(&mut World)) {
    let Some(mut seats) = (world.get_resource_mut::<Seats>())
        .map(|mut seats| std::mem::take(seats.bypass_change_detection()))
    else {
        return;
    };
    let registered = world.remove_resource::<Registered>().unwrap_or_default();
    // Only the player who has the mouse points with it.
    let reading = world.get_resource::<Reading>().copied();
    let keys = seats.keys() == at;
    if let Some(own) = seats.world_mut(at) {
        let devices = devices();
        let lent: Vec<_> = (registered.own.iter())
            .filter(|own| devices.contains(&own.kind))
            .map(|kind| (kind, (kind.swap_in)(own, world)))
            .collect();
        world.insert_resource(Reading {
            keys,
            ..reading.unwrap_or(Reading::ALL)
        });
        f(world);
        match reading {
            Some(reading) => world.insert_resource(reading),
            None => {
                world.remove_resource::<Reading>();
            }
        }
        for (kind, changed) in lent {
            if let Some(changed) = changed {
                (kind.swap_out)(own, world, changed);
            }
        }
    }
    if let Some(mut kept) = world.get_resource_mut::<Seats>() {
        *kept.bypass_change_detection() = seats;
    }
    world.insert_resource(registered);
}

/// Runs the systems of `phase` for each further player who has a seat.
fn run(world: &mut World, phase: Phase) {
    let playing =
        (world.get_resource::<FurtherSeats>()).map_or_else(Vec::new, |seats| seats.0.clone());
    if playing.iter().all(Option::is_none) {
        // Nothing of a game that ended is left for the next one.
        if let Some(mut registered) = world.get_resource_mut::<Registered>()
            && !registered.made.is_empty()
        {
            registered.made.clear();
            registered.scripted.clear();
        }
        return;
    }
    let (Some(mut registered), Some(mut seats)) = (
        world.remove_resource::<Registered>(),
        world
            .get_resource_mut::<Seats>()
            .map(|mut seats| std::mem::take(seats.bypass_change_detection())),
    ) else {
        return;
    };
    for (at, seat) in (1..).zip(playing) {
        let Some(seat) = seat else { continue };
        let registered = &mut registered;
        if !registered.made.contains(&(phase, at)) {
            let mut schedule = Schedule::new(FurtherPlayer(phase, at));
            for (_, add) in registered.systems.iter().filter(|(when, _)| *when == phase) {
                add(&mut schedule);
            }
            world.add_schedule(schedule);
            registered.made.push((phase, at));
        }
        let own = match seats.world_mut(at) {
            Some(own) => own,
            None => (registered.scripted.entry(at)).or_insert_with(crate::split_input::own_world),
        };
        own.insert_resource(OwnSeat(seat));
        world.insert_resource(Running(at));
        let swapped: Vec<Option<Tick>> = (registered.own.iter())
            .map(|kind| (kind.swap_in)(own, world))
            .collect();
        lend_assets(own, world);
        world.run_schedule(FurtherPlayer(phase, at));
        lend_assets(own, world);
        for (kind, changed) in registered.own.iter().zip(swapped) {
            if let Some(changed) = changed {
                (kind.swap_out)(own, world, changed);
            }
        }
    }
    world.remove_resource::<Running>();
    if let Some(mut kept) = world.get_resource_mut::<Seats>() {
        *kept.bypass_change_detection() = seats;
    }
    world.insert_resource(registered);
}

/// The game ended, so nobody else plays here. The next game starts with
/// nothing of theirs.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<FurtherSeats>();
    world.insert_resource(FurtherTold::default());
    world.insert_resource(Forwarded::default());
    let seats = (world.get_resource_mut::<Seats>()).map(|mut seats| std::mem::take(&mut *seats));
    if let Some(mut seats) = seats {
        for at in 1..crate::split_views::MOST_PLAYERS {
            if let Some(own) = seats.world_mut(at) {
                crate::ui_view::further::forget(own, world);
            }
        }
        world.insert_resource(seats);
    }
    if let Some(mut registered) = world.remove_resource::<Registered>() {
        for own in registered.scripted.values_mut() {
            crate::ui_view::further::forget(own, world);
        }
        registered.made.clear();
        registered.scripted.clear();
        world.insert_resource(registered);
    }
}

/// What the further players asked for on their screens that is the same for
/// everybody, such as a graphics setting. The game takes it from the first
/// player's screens in the next frame (`take_forwarded`).
#[derive(Resource, Default)]
pub(crate) struct Forwarded(pub(crate) Vec<ui::intent::Intent>);

fn take_forwarded(
    mut forwarded: ResMut<Forwarded>,
    mut intents: ResMut<crate::ui_view::UiIntents>,
) {
    if !forwarded.0.is_empty() {
        intents.0.append(&mut forwarded.0);
    }
}

/// What the host told each further player since that player's screens last
/// took it (`hear_told`).
#[derive(Resource, Default)]
pub(crate) struct FurtherTold(pub(crate) BTreeMap<usize, crate::solo::Told>);

/// What the host told the player goes to their feedback and their screens.
/// A movie, the credits and the end of the game fill the whole window, and
/// the first player is told of them too, so they are left to that player.
fn hear_told(
    running: Res<Running>,
    mut waiting: ResMut<FurtherTold>,
    told: Option<ResMut<crate::loot::Told>>,
    shown: Option<ResMut<crate::script_screens::Shown>>,
) {
    use sim::notice::Screen;
    let Some(news) = waiting.0.remove(&running.0) else {
        return;
    };
    if let Some(mut told) = told {
        told.0.extend(news.notices);
    }
    if let Some(mut shown) = shown {
        let own = (news.screens.into_iter()).filter(|screen| {
            !matches!(screen, Screen::Movie { .. } | Screen::Credits | Screen::End)
        });
        shown.0.extend(own);
    }
}

/// The resources of `game` that each player has of their own, and the
/// systems that run the further players' (see the module's docs).
pub struct PlayerScreensPlugin;

impl Plugin for PlayerScreensPlugin {
    fn build(&self, app: &mut App) {
        // What they press, and the seat they press it for.
        app.own_resource::<Actions>(fresh)
            .own_resource::<ModActions>(fresh)
            .own_resource::<PadPresses>(fresh)
            .own_resource::<PadMap>(fresh)
            .own_resource::<PadFeel>(fresh)
            .own_resource::<KeyMap>(fresh)
            .own_resource::<MouseFeel>(fresh)
            .own_resource::<ButtonInput<KeyCode>>(fresh)
            .own_resource::<ButtonInput<MouseButton>>(fresh)
            .own_resource::<AccumulatedMouseMotion>(fresh)
            .own_resource::<Messages<MouseWheel>>(fresh)
            .own_resource::<ScriptedPlayInput>(fresh)
            .own_resource::<OwnSeat>(|_| OwnSeat(sim::Seat(0)))
            // What they ask of their character, and what it is aimed at.
            .own_resource::<Outgoing>(fresh)
            .own_resource::<BarUse>(fresh)
            .own_resource::<Targeted>(fresh)
            .own_resource::<crate::hud_api::ActionLockState>(fresh)
            .own_resource::<SelectedPower>(fresh)
            .own_resource::<crate::ui_view::UiOpen>(fresh)
            // Their interface, and the duel options that it reads.
            .own_resource::<crate::settings::DuelOptions>(|world| {
                world.resource::<crate::settings::DuelOptions>().clone()
            })
            .own_resource::<crate::ui_view::UiIntents>(fresh)
            .own_resource::<Ui>(interface);
        app.init_resource::<Forwarded>()
            .init_resource::<FurtherTold>()
            .further_systems(Phase::Screens, |schedule| {
                schedule.add_systems(
                    hear_told
                        .before(crate::character::Viewed)
                        .before(crate::ui_view::Stepped),
                );
            })
            .add_systems(
                Update,
                take_forwarded
                    .run_if(resource_exists::<crate::ui_view::UiIntents>)
                    .before(crate::ui_view::Stepped),
            );
        app.add_systems(
            PreUpdate,
            (|world: &mut World| run(world, Phase::Input))
                .in_set(FurtherPlayersRun(Phase::Input))
                .after(crate::pad::Sampled)
                .after(crate::hud_api::Picked)
                .after(crate::hud_api::BarUsed)
                .after(crate::hud_api::WheelReleased),
        )
        .add_systems(
            Update,
            (|world: &mut World| run(world, Phase::Screens))
                .in_set(FurtherPlayersRun(Phase::Screens))
                .after(crate::ui_view::Stepped),
        )
        .add_systems(
            PostUpdate,
            (|world: &mut World| run(world, Phase::View))
                .in_set(FurtherPlayersRun(Phase::View))
                .after(bevy::transform::TransformSystems::Propagate)
                .after(CopiesPlaced)
                .after(crate::target_view::TargetViewUpdated)
                .after(crate::ui_view::Floated)
                .before(bevy::asset::AssetEventSystems)
                .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
        );
    }
}

/// The settings of the player whose systems run now, for what is made of them
/// when it is first needed.
pub fn own_settings(world: &World) -> crate::settings::Settings {
    let at = world
        .get_resource::<Running>()
        .map_or(0, |running| running.0);
    (world.get_resource::<crate::settings::Settings>())
        .map_or_else(crate::settings::Settings::defaults, |settings| {
            settings.of_player(at)
        })
}

/// The composites that draw the interface of the player whose systems run
/// now. The first player's are on the screens' camera and on the camera that
/// stands in for it (`ui_view::host_composite`).
#[derive(SystemParam)]
pub struct OwnComposites<'w, 's> {
    all: Query<'w, 's, (&'static mut UiComposite, Option<&'static PlayerScreen>)>,
    running: Option<Res<'w, Running>>,
}

impl OwnComposites<'_, '_> {
    pub fn iter_mut(&mut self) -> impl Iterator<Item = Mut<'_, UiComposite>> {
        let at = self.running.as_ref().map_or(0, |running| running.0);
        (self.all.iter_mut())
            .filter(move |(_, screen)| screen.map_or(0, |screen| screen.0) == at)
            .map(|(composite, _)| composite)
    }
}

/// The camera that the player whose systems run now sees the world through:
/// the scene's for the first player, and its copy for each of the others
/// (`split_views`). None while the player's half is not drawn.
#[derive(SystemParam)]
pub struct OwnCamera<'w, 's> {
    scene: Query<'w, 's, (&'static GlobalTransform, &'static Camera), SceneCamera>,
    copies: Query<
        'w,
        's,
        (
            &'static GlobalTransform,
            &'static Camera,
            &'static SplitView,
        ),
    >,
    running: Option<Res<'w, Running>>,
}

impl OwnCamera<'_, '_> {
    pub fn get(&self) -> Option<(&GlobalTransform, &Camera)> {
        let Some(running) = &self.running else {
            return self.scene.single().ok();
        };
        (self.copies.iter())
            .find(|(.., view)| view.0 as usize == running.0)
            .map(|(place, camera, _)| (place, camera))
    }
}

/// A resource that starts as its default.
pub fn fresh<R: Default>(_: &World) -> R {
    R::default()
}

/// A further player's interface, with no screen open. It draws from the
/// first player's files (`Ui::assets`), which are lent to it while it does.
fn interface(world: &World) -> Ui {
    let headless = world.get_resource::<crate::scene::Headless>();
    Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel {
            further: true,
            ..default()
        },
        headless.is_some_and(|headless| headless.0),
    )
}

/// The interface of the further player `at`, which their own world keeps.
pub(crate) fn further_ui(world: &World, at: usize) -> Option<&Ui> {
    let with_devices = (world.get_resource::<Seats>()).and_then(|seats| seats.world(at));
    let own = with_devices.or_else(|| world.get_resource::<Registered>()?.scripted.get(&at))?;
    own.get_resource::<Ui>()
}

/// The world that keeps what is player `at`'s own (1 is the second player).
#[cfg(feature = "probes")]
pub fn kept<T>(world: &mut World, at: usize, read: impl FnOnce(&mut World) -> T) -> Option<T> {
    if let Some(mut seats) = world.get_resource_mut::<Seats>()
        && let Some(own) = seats.world_mut(at)
    {
        return Some(read(own));
    }
    let mut registered = world.get_resource_mut::<Registered>()?;
    Some(read(registered.scripted.get_mut(&at)?))
}

#[cfg(feature = "probes")]
#[path = "player_screens_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
