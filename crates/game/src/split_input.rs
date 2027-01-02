//! The input of the further players on this machine (splitscreen).
//!
//! The first player's input is what the game always read: the keyboard, the
//! mouse and every controller no other player has. A further player has one
//! controller of their own. `route` takes the component Bevy reads that
//! controller through (`Gamepad`) off it, so nothing that reads the first
//! player's input hears it: not play, the menus, conversations or photo
//! mode. What the controller sends goes to a small world of that player's
//! own instead (`Further`), which reads it with the same code as the
//! first player's (`pad::sample`) and with that player's own controls
//! (`Settings::of_player`). So no button of one player can reach another.
//!
//! Who has which controller (`Seats::assign`): a further player takes the
//! last controller connected that nobody has. With one controller the second
//! player has it, and the first plays with the keyboard and the mouse. A
//! player keeps a controller until it is disconnected, and has it again when
//! it comes back. Meanwhile the world waits (`Seats::lost`).

use bevy::app::Main;
use bevy::ecs::message::MessageCursor;
use bevy::input::InputSystems;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent,
    RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::prelude::*;
use sim::Seat;
use sim::{Command, Snapshot};

use crate::hud_api::BarUse;
use crate::pad::{Actions, ModActions, PadFeel, PadMap, PadPresses, Settled, SticksPlugin};
use crate::sim_host::{Controls, InHand, Look, player_command};

/// A controller a further player has.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    /// Its entity in the game's world.
    pad: Entity,
    /// How it connected, to give it back or to have it again.
    connection: GamepadConnection,
    plugged: bool,
}

/// A further player's own input: the world that reads their controller, and
/// what they look at and have chosen.
struct Further {
    /// Bevy's input and `pad::sample` alone, run once a frame (`step`).
    world: World,
    /// The controller's entity in `world`.
    pad: Entity,
    held: Option<Held>,
    look: Option<Look>,
    controls: Controls,
}

impl Further {
    fn new() -> Further {
        let mut app = App::new();
        app.add_plugins((bevy::input::InputPlugin, SticksPlugin))
            .insert_resource(crate::scene::Headless(false))
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<PadPresses>()
            .init_resource::<Time>()
            .insert_resource(crate::movie_view::Showing(false))
            .add_systems(PreUpdate, crate::pad::sample.after(Settled));
        app.finish();
        app.cleanup();
        let mut world = std::mem::take(app.world_mut());
        let pad = world.spawn_empty().id();
        Further {
            world,
            pad,
            held: None,
            look: None,
            controls: Controls::default(),
        }
    }

    /// The controller connects or disconnects in this player's world.
    fn connect(&mut self, connection: GamepadConnection) {
        let event = GamepadConnectionEvent::new(self.pad, connection);
        self.world.write_message(event);
    }

    fn actions(&self) -> Actions {
        *self.world.resource::<Actions>()
    }
}

/// The further players' input, from the second player on. Empty in a game
/// of one player here, which is then read as it always was.
#[derive(Resource, Default)]
pub struct Seats {
    players: Vec<Option<Further>>,
    raw: MessageCursor<RawGamepadEvent>,
    connections: MessageCursor<GamepadConnectionEvent>,
}

impl Seats {
    /// As many further players as `plays` has entries, each with a
    /// controller where it is true (the others play a script). A player who
    /// had one keeps it.
    pub fn set(&mut self, plays: &[bool]) {
        self.players.resize_with(plays.len(), || None);
        for (player, with_pad) in self.players.iter_mut().zip(plays) {
            match with_pad {
                true if player.is_none() => *player = Some(Further::new()),
                true => {}
                false => *player = None,
            }
        }
    }

    /// The first further player whose controller is unplugged, or who has
    /// none yet: 1 for the second player.
    pub fn lost(&self) -> Option<usize> {
        self.players
            .iter()
            .position(|player| {
                player
                    .as_ref()
                    .is_some_and(|player| player.held.as_ref().is_none_or(|held| !held.plugged))
            })
            .map(|at| at + 1)
    }

    /// Whether a further player has `pad`.
    fn has(&self, pad: Entity) -> bool {
        self.players
            .iter()
            .flatten()
            .any(|player| player.held.as_ref().is_some_and(|held| held.pad == pad))
    }

    /// The actions of player `at` (1 is the second player), where they play
    /// with a controller.
    pub fn actions(&self, at: usize) -> Option<Actions> {
        let player = self.players.get(at.checked_sub(1)?)?.as_ref()?;
        Some(player.actions())
    }

    /// The look of player `at` in `snapshot`, turned by this frame's stick,
    /// and what they chose this frame. Called once a frame.
    pub fn turn(&mut self, at: usize, snapshot: &Snapshot, seat: Option<Seat>) {
        let Some(player) = at
            .checked_sub(1)
            .and_then(|at| self.players.get_mut(at))
            .and_then(Option::as_mut)
        else {
            return;
        };
        let Some(seat) = seat else {
            player.look = None;
            return;
        };
        let body = snapshot.body(seat);
        let raised = body
            .and_then(|entity| entity.fighter.as_ref())
            .filter(|fighter| fighter.alive())
            .map_or(0.0, |fighter| fighter.shooting.aim_share());
        let ads = (player.world.get_resource::<PadFeel>()).map_or(1.0, |feel| feel.ads);
        let actions = player.actions();
        let turn = crate::pad::aimed_turn(
            actions.turn,
            raised,
            ads,
            crate::camera_tune::aimed_zoom(None),
        );
        let held = crate::sim_host::held_pitch(snapshot, seat);
        let look = player
            .look
            .get_or_insert_with(|| Look::resumed(snapshot, seat, 0.0));
        look.turn(turn, held);
        let talk = snapshot.talk_for(seat);
        player.controls.update(&actions, talk, None);
    }

    /// The command of player `at` for a tick, whose seat moves the body it
    /// has in `snapshot`. None while they have no controller.
    pub fn command(
        &self,
        at: usize,
        (snapshot, level): (&Snapshot, &sim::Level),
        seat: Seat,
    ) -> Option<Command> {
        let player = self.players.get(at.checked_sub(1)?)?.as_ref()?;
        let look = player.look?;
        let bar = BarUse::default();
        Some(player_command(
            &player.actions(),
            look,
            (&player.controls, &bar),
            || InHand::of(snapshot, level, seat),
        ))
    }
}

/// Gives the further players their controllers and what those sent, and runs
/// each player's own input for this frame (see the module's docs). Before
/// Bevy reads the controllers for the first player.
pub(crate) fn route(world: &mut World) {
    let Some(mut seats) = world.get_resource_mut::<Seats>() else {
        return;
    };
    let mut seats = std::mem::take(&mut *seats);
    if !seats.players.is_empty() {
        hear(&mut seats, world);
        assign(&mut seats, world);
        step(&mut seats, world);
    }
    world.insert_resource(seats);
}

/// What the controllers sent since the last frame, each to the player who has
/// it.
fn hear(seats: &mut Seats, world: &mut World) {
    let connections: Vec<GamepadConnectionEvent> = world
        .get_resource::<Messages<GamepadConnectionEvent>>()
        .map(|sent| seats.connections.read(sent).cloned().collect())
        .unwrap_or_default();
    let raw: Vec<RawGamepadEvent> = world
        .get_resource::<Messages<RawGamepadEvent>>()
        .map(|sent| seats.raw.read(sent).cloned().collect())
        .unwrap_or_default();
    for player in seats.players.iter_mut().flatten() {
        let Some(mut held) = player.held.clone() else {
            continue;
        };
        for event in connections.iter().filter(|event| event.gamepad == held.pad) {
            held.plugged = matches!(event.connection, GamepadConnection::Connected { .. });
            if held.plugged {
                held.connection = event.connection.clone();
            }
            player.connect(event.connection.clone());
        }
        let own = player.pad;
        for event in &raw {
            let event = match event {
                RawGamepadEvent::Button(sent) if sent.gamepad == held.pad => {
                    RawGamepadButtonChangedEvent::new(own, sent.button, sent.value).into()
                }
                RawGamepadEvent::Axis(sent) if sent.gamepad == held.pad => {
                    RawGamepadAxisChangedEvent::new(own, sent.axis, sent.value).into()
                }
                _ => continue,
            };
            player.world.write_message::<RawGamepadEvent>(event);
        }
        player.held = Some(held);
    }
}

/// A controller for each further player without one, and every controller a
/// further player has out of the first player's input.
fn assign(seats: &mut Seats, world: &mut World) {
    let mut free: Vec<(Entity, GamepadConnection)> = world
        .query::<(Entity, &Gamepad, Option<&Name>)>()
        .iter(world)
        .map(|(pad, gamepad, name)| {
            let connection = GamepadConnection::Connected {
                name: name.map_or_else(String::new, |name| name.to_string()),
                vendor_id: gamepad.vendor_id(),
                product_id: gamepad.product_id(),
            };
            (pad, connection)
        })
        .collect();
    // One that came back is a controller of the game's world again.
    let (back, mut free): (Vec<_>, Vec<_>) = {
        free.sort_by_key(|(pad, _)| *pad);
        free.into_iter().partition(|(pad, _)| seats.has(*pad))
    };
    let mut taken: Vec<Entity> = back.into_iter().map(|(pad, _)| pad).collect();
    for (at, player) in seats.players.iter_mut().enumerate() {
        let Some(player) = player.as_mut().filter(|player| player.held.is_none()) else {
            continue;
        };
        let Some((pad, connection)) = free.pop() else {
            continue;
        };
        info!(target: "pad", player = at + 2, ?pad, "a controller is a further player's");
        if let Some(mut settings) = world.get_resource_mut::<crate::settings::Settings>() {
            settings.seat_player(at + 1);
        }
        player.connect(connection.clone());
        player.held = Some(Held {
            pad,
            connection,
            plugged: true,
        });
        taken.push(pad);
    }
    for pad in taken {
        world.entity_mut(pad).remove::<Gamepad>();
    }
}

/// Each further player's input for this frame, with their own controls
/// (`Settings::of_player`), and none of it while a conversation or a movie
/// has the whole screen.
fn step(seats: &mut Seats, world: &World) {
    let replies = world.get_resource::<crate::dialogue_view::ReplyInput>();
    let movie = world.get_resource::<crate::movie_view::Showing>();
    let busy = replies.is_some_and(|replies| replies.active) || movie.is_some_and(|movie| movie.0);
    let time = world.get_resource::<Time>().copied().unwrap_or_default();
    // Each player's own controls, read again only when a setting changed.
    let settings = world.get_resource_ref::<crate::settings::Settings>();
    for (at, player) in (1..).zip(&mut seats.players) {
        let Some(player) = player else {
            continue;
        };
        let own = &mut player.world;
        own.insert_resource(time);
        own.insert_resource(crate::movie_view::Showing(busy));
        if let Some(settings) = &settings
            && (settings.is_changed() || !own.contains_resource::<PadMap>())
        {
            let settings = settings.of_player(at);
            own.insert_resource(settings.pads());
            own.insert_resource(settings.pad());
        }
        own.run_schedule(Main);
        own.clear_trackers();
    }
}

/// The further players' controllers (see the module's docs).
pub struct SplitInputPlugin;

impl Plugin for SplitInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Seats>()
            .add_systems(PreUpdate, route.before(InputSystems));
    }
}

#[cfg(feature = "probes")]
#[path = "split_input_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
