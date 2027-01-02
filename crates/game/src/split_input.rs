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
//! Who has which device: the settings say it (`Devices`, `give`), for each
//! controller and for the keyboard with the mouse. A further player the
//! settings give nothing takes the last controller connected that nobody
//! has (`assign`). With one controller the second player has it, and the
//! first plays with the keyboard and the mouse. A player keeps a controller
//! until it is given to somebody else, and has it again when it was
//! disconnected and comes back. Meanwhile the world waits (`Seats::lost`). A
//! controller that was never connected before takes the place of a lost one,
//! and one that the first player already has does not.
//!
//! The keyboard and the mouse go to a further player the same way: what
//! they sent leaves the game's world before Bevy reads it (`hear`). They
//! stay the first player's while the first has no controller, so that
//! somebody can always use the menus.

use std::collections::BTreeMap;

use bevy::app::Main;
use bevy::ecs::message::MessageCursor;
use bevy::input::InputSystems;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent,
    RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::input::keyboard::{Key, KeyboardFocusLost, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseMotion, MouseButtonInput, MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::Seat;
use sim::{Command, Snapshot};

use crate::hud_api::BarUse;
use crate::pad::{Actions, ModActions, PadFeel, PadMap, PadPresses, Settled, SticksPlugin};
use crate::settings::{MouseFeel, Settings};
use crate::sim_host::{Controls, InHand, Look, player_command};

/// The settings that say who has a device begin so.
const DEVICE: &str = "device.";

/// The setting that says who has the keyboard and the mouse: the player's
/// number, `1` for the first.
const KEYS: &str = "device.keys";

/// Who the settings give each device to. A player is counted from 0, the
/// first player. A device nobody was given is given out by `assign`.
#[derive(Debug, Clone, Default, PartialEq)]
struct Devices {
    keys: usize,
    /// By the controller's name (`name_pads`).
    pads: BTreeMap<String, usize>,
}

impl Devices {
    fn of(settings: &Settings) -> Devices {
        let player = |value: &str| value.parse::<usize>().ok()?.checked_sub(1);
        let pads = settings.values().iter().filter_map(|(key, value)| {
            let pad = key.strip_prefix(DEVICE).filter(|_| key != KEYS)?;
            Some((pad.to_string(), player(value)?))
        });
        Devices {
            keys: settings.value(KEYS).and_then(player).unwrap_or(0),
            pads: pads.collect(),
        }
    }
}

/// Gives the keyboard and the mouse (`pad` none) or the controller named
/// `pad` (`Seats::pads`) to player `at`, 0 for the first, and keeps that in
/// the settings file.
pub fn give(settings: &mut Settings, pad: Option<&str>, at: usize) {
    let key = pad.map_or_else(|| KEYS.to_string(), |pad| format!("{DEVICE}{pad}"));
    settings.apply(&key, &(at + 1).to_string());
}

/// A controller's entity, which sorts by the order the controllers were
/// first connected in. An `Entity` alone sorts the other way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Nth(Entity);

impl Ord for Nth {
    fn cmp(&self, other: &Nth) -> std::cmp::Ordering {
        let key = |nth: &Nth| (nth.0.index_u32(), nth.0);
        key(self).cmp(&key(other))
    }
}

impl PartialOrd for Nth {
    fn partial_cmp(&self, other: &Nth) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A name for each of `pads`, which are all the controllers connected, in
/// the order they were first connected: what the controller calls itself
/// and its maker's numbers, and which one it is among its like (`#1`, `#2`).
/// Two controllers of one kind cannot be told apart by more than that
/// order.
///
/// A controller keeps the name it has in `names` when another of its kind
/// goes. The next new one takes the lowest number that none of `pads` has.
fn name_pads(names: &mut BTreeMap<Nth, String>, pads: &BTreeMap<Nth, GamepadConnection>) {
    for (pad, connection) in pads {
        let kind = match connection {
            GamepadConnection::Connected {
                name,
                vendor_id,
                product_id,
            } => format!(
                "{name}:{:04x}:{:04x}",
                vendor_id.unwrap_or(0),
                product_id.unwrap_or(0)
            ),
            GamepadConnection::Disconnected => String::new(),
        };
        let others: Vec<&String> = (names.iter())
            .filter(|(other, _)| *other != pad && pads.contains_key(other))
            .map(|(_, name)| name)
            .collect();
        let had = names.get(pad);
        if had.is_some_and(|had| !others.contains(&had)) {
            continue;
        }
        let name = (1..).map(|nth| format!("{kind}#{nth}"));
        let name = name.into_iter().find(|name| !others.contains(&name));
        names.extend(name.map(|name| (*pad, name)));
    }
}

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
    /// Whether they have the keyboard and the mouse.
    keys: bool,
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
        // The mouse always turns this player's view: they have no pointer
        // outside a menu, and the game's window belongs to another world.
        world.spawn((
            PrimaryWindow,
            CursorOptions {
                grab_mode: CursorGrabMode::Locked,
                ..default()
            },
        ));
        Further {
            world,
            pad,
            held: None,
            keys: false,
            look: None,
            controls: Controls::default(),
        }
    }

    /// The controller connects or disconnects in this player's world.
    fn connect(&mut self, connection: GamepadConnection) {
        let event = GamepadConnectionEvent::new(self.pad, connection);
        self.world.write_message(event);
    }

    /// Has the controller `pad`, connected as `connection`.
    fn take(&mut self, pad: Entity, connection: GamepadConnection) {
        self.connect(connection.clone());
        self.held = Some(Held {
            pad,
            connection,
            plugged: true,
        });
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
    /// What the settings last said (`Devices`).
    devices: Devices,
    /// The player who has the keyboard and the mouse, 0 for the first.
    keys: usize,
    /// Each controller connected, its name and the player who has it.
    pads: Vec<(String, usize)>,
    /// The name of every controller seen so far (`name_pads`).
    names: BTreeMap<Nth, String>,
    /// Controllers of players who left, for the first player to have back.
    left: Vec<(Entity, GamepadConnection)>,
    raw: MessageCursor<RawGamepadEvent>,
    connections: MessageCursor<GamepadConnectionEvent>,
}

impl Seats {
    /// As many further players as `plays` has entries, each with a
    /// controller where it is true (the others play a script). A player who
    /// had one keeps it. The first player has the controllers of those who
    /// are gone.
    pub fn set(&mut self, plays: &[bool]) {
        for (at, player) in self.players.iter_mut().enumerate() {
            if !plays.get(at).is_some_and(|with_pad| *with_pad) {
                let held = player.take().and_then(|player| player.held);
                let held = held.filter(|held| held.plugged);
                self.left
                    .extend(held.map(|held| (held.pad, held.connection)));
            }
        }
        self.players.resize_with(plays.len(), || None);
        for (player, with_pad) in self.players.iter_mut().zip(plays) {
            match with_pad {
                true if player.is_none() => *player = Some(Further::new()),
                true => {}
                false => *player = None,
            }
        }
    }

    /// Every controller connected, by the name `give` takes, and the player
    /// who has it (0 for the first). Empty in a game of one player.
    pub fn pads(&self) -> &[(String, usize)] {
        &self.pads
    }

    /// Who has the keyboard and the mouse, 0 for the first player.
    pub fn keys(&self) -> usize {
        self.keys
    }

    /// The first further player with nothing to play with: no keyboard, and
    /// a controller that is unplugged or none yet. 1 for the second player.
    pub fn lost(&self) -> Option<usize> {
        self.players
            .iter()
            .position(|player| {
                player.as_ref().is_some_and(|player| {
                    !player.keys && player.held.as_ref().is_none_or(|held| !held.plugged)
                })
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
        let mouse = crate::sim_host::mouse_look(
            (player.world.get_resource::<AccumulatedMouseMotion>()).filter(|_| player.keys),
            player.world.get_resource::<MouseFeel>(),
            true,
        );
        look.turn(turn + mouse, held);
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
    for (pad, connection) in seats.left.drain(..) {
        world.write_message(GamepadConnectionEvent::new(pad, connection));
    }
    if !seats.players.is_empty() {
        if let Some(settings) = world.get_resource::<Settings>() {
            seats.devices = Devices::of(settings);
        }
        hear(&mut seats, world);
        assign(&mut seats, world);
        give_keys(&mut seats, world);
        let turned = step(&mut seats, world);
        // Kept as the first player's view key keeps it (`play_view`).
        for at in turned {
            if let Some(mut settings) = world.get_resource_mut::<Settings>() {
                let first = settings.of_player(at).first_person();
                let view = if first { "third" } else { "first" };
                settings.apply_for(at, "camera.view", view);
            }
        }
    } else if seats.keys != 0 {
        seats.keys = 0;
        let_go(world);
    }
    world.insert_resource(seats);
}

/// What the devices sent since the last frame, each to the player who has
/// it.
fn hear(seats: &mut Seats, world: &mut World) {
    let typing = (seats.keys.checked_sub(1)).and_then(|at| seats.players.get_mut(at)?.as_mut());
    if let Some(player) = typing {
        hand_over::<KeyboardInput>(world, &mut player.world);
        hand_over::<KeyboardFocusLost>(world, &mut player.world);
        hand_over::<MouseButtonInput>(world, &mut player.world);
        hand_over::<MouseMotion>(world, &mut player.world);
        hand_over::<MouseWheel>(world, &mut player.world);
    }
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

/// Every controller to the player who is to have it (see the module's docs),
/// and every one a further player has out of the first player's input.
fn assign(seats: &mut Seats, world: &mut World) {
    // All the controllers connected: those the game's world reads, and
    // those the further players have.
    let mut all: BTreeMap<Nth, GamepadConnection> = world
        .query::<(Entity, &Gamepad, Option<&Name>)>()
        .iter(world)
        .map(|(pad, gamepad, name)| {
            let connection = GamepadConnection::Connected {
                name: name.map_or_else(String::new, |name| name.to_string()),
                vendor_id: gamepad.vendor_id(),
                product_id: gamepad.product_id(),
            };
            (Nth(pad), connection)
        })
        .collect();
    let held = (seats.players.iter().flatten()).filter_map(|player| player.held.as_ref());
    let gone: Vec<Nth> = (held.clone())
        .filter(|held| !held.plugged)
        .map(|held| Nth(held.pad))
        .collect();
    // One unplugged keeps its name and its place among its like.
    all.extend(held.map(|held| (Nth(held.pad), held.connection.clone())));
    // The controllers that were never connected before.
    let new: Vec<Nth> = (all.keys().copied())
        .filter(|pad| !seats.names.contains_key(pad))
        .collect();
    name_pads(&mut seats.names, &all);
    let names: BTreeMap<Nth, String> = (all.keys())
        .filter_map(|pad| Some((*pad, seats.names.get(pad)?.clone())))
        .collect();
    let players = seats.players.len();
    let given: BTreeMap<Nth, usize> = names
        .iter()
        .filter_map(|(pad, name)| {
            let at = *seats.devices.pads.get(name)?;
            (at <= players).then_some((*pad, at))
        })
        .collect();

    // A controller given to somebody else is let go first. So is one that
    // nobody gave its player, when that player is to have the keyboard or
    // another controller. The first player has it back as if it had just been
    // connected. A player whose controller is unplugged lets go of it for one
    // that was never connected before and that nobody was given.
    let mut stand_ins = (new.into_iter()).filter(|pad| !given.contains_key(pad));
    let mut stands_in: BTreeMap<usize, Nth> = BTreeMap::new();
    for (at, player) in (1..).zip(&mut seats.players) {
        let Some(player) = player else { continue };
        let Some(held) = &player.held else { continue };
        let given_to = given.get(&Nth(held.pad)).copied();
        let another =
            (given.iter()).any(|(pad, to)| *to == at && pad.0 != held.pad && !gone.contains(pad));
        let mut lets_go = given_to.map_or(seats.devices.keys == at || another, |to| to != at);
        if !held.plugged
            && !lets_go
            && let Some(pad) = stand_ins.next()
        {
            stands_in.insert(at, pad);
            lets_go = true;
        }
        if lets_go {
            let (pad, connection, plugged) = (held.pad, held.connection.clone(), held.plugged);
            player.connect(GamepadConnection::Disconnected);
            player.held = None;
            if plugged {
                world.write_message(GamepadConnectionEvent::new(pad, connection));
            }
        }
    }
    for at in 1..=players {
        let wants = seats.players[at - 1]
            .as_ref()
            .is_some_and(|player| player.held.is_none());
        if !wants {
            continue;
        }
        let own = (given.iter())
            .find(|(pad, to)| **to == at && !gone.contains(pad))
            .map(|(pad, _)| *pad)
            .or_else(|| stands_in.get(&at).copied());
        // Nobody's: the last one connected. None for a player who is to
        // have the keyboard.
        let free = (names.keys().rev().copied())
            .find(|pad| !given.contains_key(pad) && !gone.contains(pad) && !seats.has(pad.0))
            .filter(|_| seats.devices.keys != at);
        let Some(pad) = own.or(free) else { continue };
        let Some(player) = seats.players[at - 1].as_mut() else {
            continue;
        };
        info!(target: "pad", player = at + 1, pad = names[&pad], "a controller is a further player's");
        player.take(pad.0, all[&pad].clone());
        if let Some(mut settings) = world.get_resource_mut::<Settings>() {
            settings.seat_player(at);
        }
    }
    let mut pads = Vec::new();
    for (pad, name) in names {
        let owner = seats.players.iter().position(|player| {
            (player.as_ref().and_then(|player| player.held.as_ref()))
                .is_some_and(|held| held.pad == pad.0)
        });
        if owner.is_some() {
            world.entity_mut(pad.0).remove::<Gamepad>();
        }
        pads.push((name, owner.map_or(0, |at| at + 1)));
    }
    seats.pads = pads;
}

/// The keyboard and the mouse to the player who is to have them: the one the
/// settings name, or the first player while the first has no controller.
/// What was held on them is let go as they change hands.
fn give_keys(seats: &mut Seats, world: &mut World) {
    let wanted = seats.devices.keys;
    let first_has_pad = seats.pads.iter().any(|(_, at)| *at == 0);
    let there = (wanted.checked_sub(1))
        .is_some_and(|at| seats.players.get(at).is_some_and(Option::is_some) && first_has_pad);
    let now = if there { wanted } else { 0 };
    if now == seats.keys {
        return;
    }
    info!(target: "pad", player = now + 1, "the keyboard and the mouse are another player's");
    seats.keys = now;
    let_go(world);
    for (at, player) in (1..).zip(&mut seats.players) {
        if let Some(player) = player {
            player.keys = at == now;
            let_go(&mut player.world);
        }
    }
}

/// Every key and mouse button of `world` is up.
fn let_go(world: &mut World) {
    if let Some(mut keys) = world.get_resource_mut::<ButtonInput<KeyCode>>() {
        keys.reset_all();
    }
    if let Some(mut keys) = world.get_resource_mut::<ButtonInput<Key>>() {
        keys.reset_all();
    }
    if let Some(mut buttons) = world.get_resource_mut::<ButtonInput<MouseButton>>() {
        buttons.reset_all();
    }
}

/// The messages `M` waiting in `from` go to `to`, and are heard in `from` no
/// more.
fn hand_over<M: Message>(from: &mut World, to: &mut World) {
    if let Some(mut sent) = from.get_resource_mut::<Messages<M>>() {
        let sent: Vec<M> = sent.drain().collect();
        to.write_message_batch(sent);
    }
}

/// Each further player's input for this frame, with their own controls
/// (`Settings::of_player`), and none of it while a conversation or a movie
/// has the whole screen. Says which players pressed their key for first or
/// third person.
fn step(seats: &mut Seats, world: &World) -> Vec<usize> {
    let mut turned = Vec::new();
    let replies = world.get_resource::<crate::dialogue_view::ReplyInput>();
    let movie = world.get_resource::<crate::movie_view::Showing>();
    let busy = replies.is_some_and(|replies| replies.active) || movie.is_some_and(|movie| movie.0);
    let time = world.get_resource::<Time>().copied().unwrap_or_default();
    // Each player's own controls, read again only when a setting changed.
    let settings = world.get_resource_ref::<Settings>();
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
            own.insert_resource(settings.keys());
            own.insert_resource(settings.mouse());
        }
        own.run_schedule(Main);
        own.clear_trackers();
        if player.actions().pressed(crate::settings::Action::View) {
            turned.push(at);
        }
    }
    turned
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
