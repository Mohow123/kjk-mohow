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
//! Who has which device: the settings say it (`Devices`), for each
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

use std::collections::{BTreeMap, BTreeSet};

use bevy::app::Main;
use bevy::ecs::change_detection::Tick;
use bevy::ecs::message::MessageCursor;
use bevy::input::InputSystems;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, GamepadRumbleIntensity, GamepadRumbleRequest,
    RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
    gamepad_connection_system, gamepad_event_processing_system,
};
use bevy::input::keyboard::{Key, KeyboardFocusLost, KeyboardInput, keyboard_input_system};
use bevy::input::mouse::{
    MouseButtonInput, MouseMotion, MouseWheel, accumulate_mouse_motion_system,
    accumulate_mouse_scroll_system, mouse_button_input_system,
};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::Seat;
use sim::{Command, Snapshot};

use crate::hud_api::BarUse;
use crate::pad::{Actions, ModActions, PadMap, PadPresses, Settled, SticksPlugin};
use crate::settings::Settings;
use crate::sim_host::{Controls, InHand, Look, player_command};
use crate::target_view::Autopilot;

/// The settings that say who has a device begin so.
pub(crate) const DEVICE: &str = "device.";

/// The setting that says who has the keyboard and the mouse: the player's
/// number, `1` for the first.
pub(crate) const KEYS: &str = "device.keys";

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
    /// What they hold and press this frame, as play takes it (`read_own`).
    asked: Actions,
    controls: Controls,
}

/// The world that keeps what is a player's own, for a player with no devices.
pub(crate) fn own_world() -> World {
    Further::new().world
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
            .init_resource::<OwnMenu>()
            .init_resource::<crate::dialogue_view::ReplyInput>()
            .add_systems(
                PreUpdate,
                (crate::pad::sample, read_menu).chain().after(Settled),
            );
        // A few short systems, run by the thread that waits for them.
        crate::executors::one_thread(app.main_mut());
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
            asked: Actions::default(),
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
    /// The controllers, and whether the keyboard or the mouse, somebody has
    /// pressed a button on (`mark_used`).
    used: (BTreeSet<Nth>, bool),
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

    /// Who has the keyboard and the mouse, 0 for the first player.
    pub fn keys(&self) -> usize {
        self.keys
    }

    /// Whether the further player who has the keyboard and the mouse has a
    /// screen open.
    pub(crate) fn keys_in_menu(&self) -> bool {
        self.in_menu(self.keys)
    }

    /// Whether every further player has a screen open. True without any.
    pub(crate) fn all_in_menus(&self) -> bool {
        (1..=self.players.len()).all(|at| self.in_menu(at))
    }

    fn in_menu(&self, at: usize) -> bool {
        (self.world(at))
            .and_then(|own| own.get_resource::<crate::ui_view::UiOpen>())
            .is_some_and(|open| open.0)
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

    /// The world that keeps what is player `at`'s own (`player_screens`).
    /// None for one who plays a script.
    pub(crate) fn world_mut(&mut self, at: usize) -> Option<&mut World> {
        let player = self.players.get_mut(at.checked_sub(1)?)?.as_mut()?;
        Some(&mut player.world)
    }

    pub(crate) fn world(&self, at: usize) -> Option<&World> {
        let player = self.players.get(at.checked_sub(1)?)?.as_ref()?;
        Some(&player.world)
    }

    /// The hold bit of player `at`'s low ready (`holster_view`), 0 while their
    /// weapon is not held low.
    pub(crate) fn lowered(&mut self, at: usize) -> u16 {
        (self.world_mut(at))
            .and_then(|own| own.get_resource::<crate::sim_host::CameraAim>())
            .map_or(0, |aim| aim.1)
    }

    /// What player `at` asks of the host, as `loot::Outgoing` has the first
    /// player's.
    pub fn asks(&mut self, at: usize) -> Vec<sim::action::Action> {
        (self.world_mut(at))
            .and_then(|own| own.get_resource_mut::<crate::loot::Outgoing>())
            .map_or_else(Vec::new, |mut outgoing| std::mem::take(&mut outgoing.0))
    }

    /// The actions of player `at` (1 is the second player), where they play
    /// with a controller.
    pub fn actions(&self, at: usize) -> Option<Actions> {
        let player = self.players.get(at.checked_sub(1)?)?.as_ref()?;
        Some(player.actions())
    }

    /// The look of player `at` in `snapshot`, turned as their input says this
    /// frame (`read_own`), and what they chose. Called once a frame.
    pub fn turn(&mut self, at: usize, snapshot: &Snapshot, seat: Option<Seat>) {
        let Some(player) = at
            .checked_sub(1)
            .and_then(|at| self.players.get_mut(at))
            .and_then(Option::as_mut)
        else {
            return;
        };
        let read =
            (player.world.get_resource_mut::<OwnInput>()).and_then(|mut own| own.read.take());
        player.asked = Actions::default();
        let Some(seat) = seat else {
            player.look = None;
            player.world.remove_resource::<OwnInput>();
            return;
        };
        let look = player
            .look
            .get_or_insert_with(|| Look::resumed(snapshot, seat, 0.0));
        if let Some(read) = read {
            if let Some(turn) = read.turn {
                look.turn(turn, crate::sim_host::held_pitch(snapshot, seat));
            }
            player.asked = read.actions.unwrap_or_default();
            let talk = snapshot.talk_for(seat);
            player.controls.update(&player.asked, talk, None);
        }
        player.world.insert_resource(OwnInput {
            look: Some(*look),
            read: None,
        });
    }

    /// The command of player `at` for a tick, whose seat moves the body it
    /// has in `snapshot`. None while they have no controller.
    pub fn command(
        &mut self,
        at: usize,
        (snapshot, level): (&Snapshot, &sim::Level),
        seat: Seat,
    ) -> Option<Command> {
        let player = self.players.get_mut(at.checked_sub(1)?)?.as_mut()?;
        let look = player.look?;
        let bar = (player.world.get_resource::<BarUse>()).cloned();
        let bar = bar.unwrap_or_default();
        let keys = player_command(&player.asked, look, (&player.controls, &bar), || {
            InHand::of(snapshot, level, seat)
        });
        // A walk to a target steers in the player's place, as it does in the
        // first player's (`target_view`).
        let mut pilot = player.world.get_resource_mut::<Autopilot>();
        let look = player.look.as_mut()?;
        Some(crate::target_view::steer(pilot.as_deref_mut(), keys, look))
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
    let mut all = connected(world);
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
        let mut lets_go = given_to.map_or(seats.devices.keys == at || another, |to| {
            to != at || (another && !held.plugged)
        });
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
    // They may never have a controller, with which `assign` does this.
    if let Some(mut settings) = world.get_resource_mut::<Settings>() {
        settings.seat_player(now);
    }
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
        let pad = player.held.as_ref().filter(|held| held.plugged);
        own.insert_resource(crate::pad::OwnPad(pad.map(|held| held.pad)));
        if let Some(settings) = &settings
            && (settings.is_changed() || !own.contains_resource::<PadMap>())
        {
            let settings = settings.of_player(at);
            own.insert_resource(settings.pads());
            own.insert_resource(settings.pad());
            own.insert_resource(settings.keys());
            own.insert_resource(settings.mouse());
            own.insert_resource(settings.camera());
            own.insert_resource(settings.aim_assist());
            settings.hold_guns(at);
        }
        own.resource_mut::<OwnMenu>().keys = player.keys;
        own.run_schedule(Main);
        own.clear_trackers();
        if player.actions().pressed(crate::settings::Action::View) {
            turned.push(at);
        }
    }
    turned
}

/// The fewest players the Assign Controllers page offers. It is open to one
/// player too, who sets up a splitscreen game with it.
const PLAYERS_SHOWN: usize = 2;

/// How long a controller picked on the Assign Controllers page vibrates.
const VIBRATES: std::time::Duration = std::time::Duration::from_millis(400);

/// The devices as the pages of the splitscreen settings show them
/// (`ui::screens::devices`, `ui::screens::places`), while one is open.
fn show_devices(
    world: &mut World,
    pads: &mut QueryState<(Entity, &Gamepad)>,
    mut before: Local<Option<Seen>>,
) {
    mark_used(world, pads);
    let open = world
        .get_resource::<crate::ui_view::Ui>()
        .is_some_and(|ui| {
            let pages = [ui::screens::devices::NAME, ui::screens::places::NAME];
            (ui.stack.screens()).any(|screen| pages.contains(&screen.0))
        });
    if !open {
        *before = None;
        return;
    }
    let now = seen(world, pads);
    if *before == now {
        return;
    }
    *before = now;
    let Some(mut seats) = world.get_resource_mut::<Seats>() else {
        return;
    };
    let mut seats = std::mem::take(&mut *seats);
    let shown = devices_shown(&mut seats, world);
    world.insert_resource(seats);
    world.resource_mut::<crate::ui_view::Ui>().vm.split = shown;
}

/// What the devices' rows are made from (`show_devices`). While it stays the
/// same, so do the rows, and they are not made again.
#[derive(Debug, PartialEq)]
struct Seen {
    settings: Option<Tick>,
    /// Each controller, who has it, whether it is connected, and whether a
    /// button on it is down.
    pads: Vec<(Entity, usize, bool, bool)>,
    /// Who has the keyboard, and whether a key is down for each player.
    keys: (usize, Vec<bool>),
    /// How many controllers somebody has used, and whether the keyboard is
    /// one of the used devices.
    used: (usize, bool),
}

fn seen(world: &World, pads: &mut QueryState<(Entity, &Gamepad)>) -> Option<Seen> {
    let seats = world.get_resource::<Seats>()?;
    let settings = world.get_resource_ref::<Settings>();
    let mut listed: Vec<_> = (pads.iter(world))
        .map(|(pad, gamepad)| (pad, 0, true, pressed(gamepad)))
        .collect();
    let mut typed = vec![typing(world)];
    for (at, player) in (1..).zip(&seats.players) {
        let Some(player) = player else {
            typed.push(false);
            continue;
        };
        typed.push(typing(&player.world));
        let down = player.world.get::<Gamepad>(player.pad).is_some_and(pressed);
        listed.extend((player.held.as_ref()).map(|held| (held.pad, at, held.plugged, down)));
    }
    Some(Seen {
        settings: settings.map(|settings| settings.last_changed()),
        pads: listed,
        keys: (seats.keys, typed),
        used: (seats.used.0.len(), seats.used.1),
    })
}

/// Whether a key or a mouse button that `world` reads is down.
fn typing(world: &World) -> bool {
    let keys = world.get_resource::<ButtonInput<KeyCode>>();
    let mouse = world.get_resource::<ButtonInput<MouseButton>>();
    keys.is_some_and(|keys| keys.get_pressed().next().is_some())
        || mouse.is_some_and(|mouse| mouse.get_pressed().next().is_some())
}

fn pressed(pad: &Gamepad) -> bool {
    pad.get_pressed().next().is_some()
}

/// Keeps which devices somebody has pressed a button on. It runs every
/// frame, so its query is made once (`pads`).
fn mark_used(world: &mut World, pads: &mut QueryState<(Entity, &Gamepad)>) {
    let mut down: Vec<Nth> = pads
        .iter(world)
        .filter(|(_, pad)| pressed(pad))
        .map(|(pad, _)| Nth(pad))
        .collect();
    let mut typed = typing(world);
    let Some(mut seats) = world.get_resource_mut::<Seats>() else {
        return;
    };
    for player in seats.players.iter().flatten() {
        typed |= typing(&player.world);
        let pad = player.world.get::<Gamepad>(player.pad);
        let held = player.held.as_ref().filter(|_| pad.is_some_and(pressed));
        down.extend(held.map(|held| Nth(held.pad)));
    }
    if typed && !seats.used.1 {
        seats.used.1 = true;
    }
    if down.iter().any(|pad| !seats.used.0.contains(pad)) {
        seats.used.0.extend(down);
    }
}

/// Every device connected, who has it, and whether a button on it is down.
fn devices_shown(seats: &mut Seats, world: &mut World) -> ui::vm::SplitView {
    let devices = (world.get_resource::<Settings>()).map_or_else(Devices::default, Devices::of);
    let keys_given =
        (world.get_resource::<Settings>()).is_some_and(|settings| settings.value(KEYS).is_some());
    let playing = !seats.players.is_empty();
    let typist = seats
        .keys
        .checked_sub(1)
        .and_then(|at| seats.players.get(at)?.as_ref());
    let keys = ui::vm::DeviceView {
        setting: KEYS.to_string(),
        name: ui::strings::DEVICE_KEYS.to_string(),
        player: match playing {
            true => Some(seats.keys),
            false => keys_given.then_some(devices.keys),
        },
        pressed: typist.map_or_else(|| typing(world), |player| typing(&player.world)),
        used: seats.used.1,
        vibrates: false,
    };

    // The controllers the game's world reads are the first player's.
    let mut pads: BTreeMap<Nth, (GamepadConnection, usize, bool)> = connected(world)
        .into_iter()
        .map(|(pad, connection)| {
            let held = world.get::<Gamepad>(pad.0).is_some_and(pressed);
            (pad, (connection, 0, held))
        })
        .collect();
    for (at, player) in (1..).zip(&seats.players) {
        let Some((player, held)) =
            (player.as_ref()).and_then(|player| Some((player, player.held.as_ref()?)))
        else {
            continue;
        };
        if held.plugged {
            let down = player.world.get::<Gamepad>(player.pad).is_some_and(pressed);
            pads.insert(Nth(held.pad), (held.connection.clone(), at, down));
        }
    }
    if !playing {
        let all = (pads.iter()).map(|(pad, (connection, ..))| (*pad, connection.clone()));
        name_pads(&mut seats.names, &all.collect());
    }
    let words = |connection: &GamepadConnection| match connection {
        GamepadConnection::Connected { name, .. } if !name.is_empty() => name.clone(),
        _ => ui::strings::CONTROLLER.to_string(),
    };
    let like = |name: &str| {
        (pads.values())
            .filter(|(connection, ..)| words(connection) == name)
            .count()
    };
    let controllers = pads.iter().filter_map(|(pad, (connection, at, pressed))| {
        let id = seats.names.get(pad)?;
        let name = words(connection);
        let number = id.rsplit_once('#').map_or("", |(_, number)| number);
        Some(ui::vm::DeviceView {
            setting: format!("{DEVICE}{id}"),
            name: match like(&name) {
                1 => name,
                _ => format!("{name} {number}"),
            },
            player: match playing {
                true => Some(*at),
                false => devices.pads.get(id).copied(),
            },
            pressed: *pressed,
            used: seats.used.0.contains(pad),
            vibrates: true,
        })
    });
    ui::vm::SplitView {
        players: (seats.players.len() + 1).max(PLAYERS_SHOWN),
        playing,
        devices: std::iter::once(keys).chain(controllers).collect(),
    }
}

/// Vibrates the controller that a player picked on the Assign Controllers
/// page, whoever has it and whether or not the game's vibration is on.
fn vibrate(world: &mut World) {
    let Some(mut intents) = world.get_resource_mut::<crate::ui_view::UiIntents>() else {
        return;
    };
    if !(intents.0.iter()).any(|intent| matches!(intent, ui::intent::Intent::Vibrate(_))) {
        return;
    }
    let mut picked = Vec::new();
    intents.0.retain(|intent| match intent {
        ui::intent::Intent::Vibrate(setting) => {
            picked.extend(setting.strip_prefix(DEVICE).map(str::to_string));
            false
        }
        _ => true,
    });
    let pads: Vec<Entity> = world
        .get_resource::<Seats>()
        .map_or_else(Vec::new, |seats| {
            (seats.names.iter())
                .filter(|(_, name)| picked.contains(name))
                .map(|(pad, _)| pad.0)
                .collect()
        });
    for gamepad in pads {
        world.write_message(GamepadRumbleRequest::Stop { gamepad });
        world.write_message(GamepadRumbleRequest::Add {
            duration: VIBRATES,
            intensity: GamepadRumbleIntensity::MAX,
            gamepad,
        });
    }
}

/// The controllers the game's world reads.
fn connected(world: &mut World) -> BTreeMap<Nth, GamepadConnection> {
    world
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
        .collect()
}

/// What a further player's devices do on that player's own screens this
/// frame (`ui_input::gather`).
#[derive(Resource, Default)]
pub(crate) struct OwnMenu {
    pub(crate) input: ui::input::UiInput,
    /// Whether the player has the keyboard and the mouse, and so a pointer.
    pub(crate) keys: bool,
    held: crate::ui_input::Held,
}

/// Reads the player's devices for their screens, in the player's own world.
/// The size of their part of the window and the pointer in it are not known
/// there (`ui_view::further`).
fn read_menu(
    (keys, mouse): (
        Option<Res<ButtonInput<KeyCode>>>,
        Option<Res<ButtonInput<MouseButton>>>,
    ),
    (mut typed, mut wheel): (MessageReader<KeyboardInput>, MessageReader<MouseWheel>),
    (pads, map): (crate::pad::Pads, Option<Res<PadMap>>),
    ui: Option<Res<crate::ui_view::Ui>>,
    talk: Res<crate::dialogue_view::ReplyInput>,
    time: Res<Time>,
    mut menu: ResMut<OwnMenu>,
) {
    // A computer's screen is a conversation, and is on the first player's
    // screens (`split_talk`).
    let open = talk.active || ui.is_some_and(|ui| ui.stack.is_open());
    let menu = &mut *menu;
    menu.input = crate::ui_input::gather(
        keys.as_deref(),
        mouse.as_deref(),
        &mut typed,
        &mut wheel,
        Some((&pads, open)),
        map.as_deref(),
        None,
        Vec2::ZERO,
        time.delta_secs(),
        &mut menu.held,
        &mut None,
        crate::input_devices::Reading::ALL,
    );
}

/// Where a further player looks, and what their input asks for this frame.
/// The same code reads it as the first player's (`sim_host::PlayerInput`).
#[derive(Resource, Default)]
pub(crate) struct OwnInput {
    look: Option<Look>,
    read: Option<crate::sim_host::Read>,
}

/// A further player's input is read (`read_own`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct OwnRead;

/// What a further player's input asks for, for their next command
/// (`Seats::turn`).
fn read_own(
    input: crate::sim_host::PlayerInput,
    (presented, seat): (
        Option<Res<crate::sim_host::PresentedSnapshot>>,
        Res<crate::sim_host::OwnSeat>,
    ),
    mut own: ResMut<OwnInput>,
) {
    own.read = (presented.zip(own.look))
        .map(|(presented, look)| input.read(presented.0.current(), seat.0, look));
}

/// The further players' controllers (see the module's docs).
pub struct SplitInputPlugin;

impl Plugin for SplitInputPlugin {
    fn build(&self, app: &mut App) {
        use crate::player_screens::{OwnResources, Phase, fresh};
        app.init_resource::<OwnInput>()
            .init_resource::<OwnMenu>()
            .init_resource::<crate::pad::OwnPad>()
            .own_resource::<crate::pad::OwnPad>(fresh)
            .own_resource::<OwnInput>(fresh)
            .own_resource::<OwnMenu>(fresh)
            .further_systems(Phase::Input, |schedule| {
                schedule.add_systems(
                    read_own
                        .in_set(OwnRead)
                        .after(crate::hud_api::Picked)
                        .after(crate::hud_api::BarUsed)
                        .after(crate::camera_tune::Steered)
                        .after(crate::holster_view::Holstered),
                );
            });
        app.init_resource::<Seats>()
            .add_systems(
                PreUpdate,
                (
                    // Before Bevy reads any device, and after everything that
                    // says what the devices sent, which is before the whole
                    // set.
                    route
                        .in_set(InputSystems)
                        .before(keyboard_input_system)
                        .before(mouse_button_input_system)
                        .before(accumulate_mouse_motion_system)
                        .before(accumulate_mouse_scroll_system)
                        .before(gamepad_connection_system)
                        .before(gamepad_event_processing_system),
                    show_devices.after(InputSystems),
                ),
            )
            .add_systems(Update, vibrate.after(crate::ui_view::Stepped));
    }
}

#[cfg(feature = "probes")]
#[path = "split_input_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
