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
        registered.own.push(Own {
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
            // Nothing locks on for them yet, and no lock of the first
            // player's is theirs.
            .own_resource::<crate::hud_api::ActionLockState>(fresh)
            .own_resource::<SelectedPower>(fresh)
            // What shakes their controller. Nothing plays it yet
            // (`unplayed`).
            .own_resource::<Messages<crate::pad::Rumble>>(fresh)
            .further_systems(Phase::View, |schedule| {
                schedule.add_systems(unplayed.after(crate::ui_view::Floated));
            })
            // Their interface, and the duel options that it reads.
            .own_resource::<crate::settings::DuelOptions>(|world| {
                world.resource::<crate::settings::DuelOptions>().clone()
            })
            .own_resource::<Ui>(interface);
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

/// What would shake a further player's controller is dropped, so that it does
/// not pile up.
fn unplayed(shakes: Option<ResMut<Messages<crate::pad::Rumble>>>) {
    if let Some(mut shakes) = shakes {
        shakes.bypass_change_detection().clear();
    }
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
        ui::vm::ViewModel::default(),
        headless.is_some_and(|headless| headless.0),
    )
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
