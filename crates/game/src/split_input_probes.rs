//! The probes of `split_input`: two players on one machine, each heard
//! through their own devices alone.

use super::*;
use crate::input_devices::InputDevices;
use crate::settings::Action;
use sim::probe::check;

/// A game's input as play has it, with the further players' (`route`).
struct Table {
    app: App,
    pads: Vec<Entity>,
}

impl Table {
    /// A game with `further` further players who each want a controller.
    fn new(further: usize) -> Table {
        let mut app = App::new();
        app.add_plugins((bevy::input::InputPlugin, SticksPlugin, SplitInputPlugin))
            .insert_resource(crate::scene::Headless(false))
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<PadPresses>()
            .init_resource::<Time>()
            .add_systems(PreUpdate, crate::pad::sample.after(Settled));
        let mut table = Table {
            app,
            pads: Vec::new(),
        };
        table.seats(|seats| seats.set(&vec![true; further]));
        table
    }

    fn seats<T>(&mut self, read: impl FnOnce(&mut Seats) -> T) -> T {
        read(&mut self.app.world_mut().resource_mut::<Seats>())
    }

    /// Another controller, connected, and a frame for it to be given out.
    fn plug(&mut self) -> usize {
        let pad = self.app.world_mut().spawn_empty().id();
        self.pads.push(pad);
        self.cable(self.pads.len() - 1, true);
        self.pads.len() - 1
    }

    fn cable(&mut self, pad: usize, plugged: bool) {
        let connection = match plugged {
            true => GamepadConnection::Connected {
                name: "probe".into(),
                vendor_id: None,
                product_id: None,
            },
            false => GamepadConnection::Disconnected,
        };
        let event = GamepadConnectionEvent::new(self.pads[pad], connection);
        self.app.world_mut().write_message(event);
        // Connected in the first frame, given out in the next.
        self.app.update();
        self.app.update();
    }

    fn button(&mut self, pad: usize, button: GamepadButton, down: bool) {
        let value = f32::from(u8::from(down));
        let event = RawGamepadButtonChangedEvent::new(self.pads[pad], button, value);
        self.app
            .world_mut()
            .write_message::<RawGamepadEvent>(event.into());
        self.app.update();
    }

    fn axis(&mut self, pad: usize, axis: GamepadAxis, value: f32) {
        let event = RawGamepadAxisChangedEvent::new(self.pads[pad], axis, value);
        self.app
            .world_mut()
            .write_message::<RawGamepadEvent>(event.into());
        self.app.update();
    }

    /// Whether each player holds `action`, the first player first.
    fn held(&mut self, action: Action) -> Vec<bool> {
        let first = self.app.world().resource::<Actions>().held(action);
        let others = self.seats(|seats| {
            (1..=seats.players.len())
                .map(|at| {
                    seats
                        .actions(at)
                        .is_some_and(|actions| actions.held(action))
                })
                .collect::<Vec<_>>()
        });
        std::iter::once(first).chain(others).collect()
    }

    /// How far each player's left stick is pushed forward, and each one's
    /// turn across.
    fn sticks(&mut self) -> Vec<(f32, f32)> {
        let first = *self.app.world().resource::<Actions>();
        let others = self.seats(|seats| {
            (1..=seats.players.len())
                .filter_map(|at| seats.actions(at))
                .collect::<Vec<_>>()
        });
        std::iter::once(first)
            .chain(others)
            .map(|actions| (actions.stick.y, actions.aim.x))
            .collect()
    }
}

pub fn probes() -> sim::probe::Checks {
    vec![
        ("split_pads_apart", pads_apart()),
        ("split_one_pad", one_pad()),
        ("split_pad_unplugged", unplugged()),
        ("split_no_menus_reached", no_menus_reached()),
        ("split_one_player_as_before", one_player()),
        ("split_devices_given", devices_given()),
        ("split_keyboard_given", keyboard_given()),
        ("split_view_key", view_key()),
        ("split_pad_replaced", replaced()),
        ("split_like_pads", like_pads()),
        ("split_keyboard_only", keyboard_only()),
        ("split_given_last", given_last()),
        ("split_same_frame", same_frame()),
        ("split_own_view", own_view()),
        ("split_own_menu", own_menu()),
        ("split_own_answers", own_answers()),
        ("split_own_terminal", own_terminal()),
        ("split_given_another_pad", given_another()),
        ("split_devices_listed", devices_listed()),
        ("split_devices_time", devices_time()),
    ]
}

/// Whether any button went down this frame.
fn any_press(presses: &PadPresses) -> bool {
    let all: Vec<GamepadButton> = GamepadButton::all().into_iter().collect();
    presses.any(&all) || presses.any_shifted(&all)
}

/// Every button and both sticks of each of three controllers reach their own
/// player alone.
fn pads_apart() -> Result<String, String> {
    let mut table = Table::new(2);
    for _ in 0..3 {
        table.plug();
    }
    // Which player each controller is.
    let mut owners = Vec::new();
    for pad in 0..3 {
        table.button(pad, GamepadButton::South, true);
        owners.push(table.held(Action::Jump));
        table.button(pad, GamepadButton::South, false);
    }
    let alone = owners
        .iter()
        .all(|held| held.iter().filter(|on| **on).count() == 1);
    let mut players: Vec<usize> = owners
        .iter()
        .filter_map(|held| held.iter().position(|on| *on))
        .collect();
    let mut mixed = Vec::new();
    for (pad, player) in players.iter().copied().enumerate() {
        for button in GamepadButton::all() {
            let before = table.app.world().resource::<Actions>().held(Action::Jump);
            table.button(pad, button, true);
            let reached: Vec<usize> = {
                let first = table.app.world().resource::<PadPresses>();
                let first = any_press(first);
                let others = table.seats(|seats| {
                    (seats.players.iter().flatten())
                        .map(|player| {
                            let presses = player.world.resource::<PadPresses>();
                            any_press(presses)
                        })
                        .collect::<Vec<_>>()
                });
                std::iter::once(first)
                    .chain(others)
                    .enumerate()
                    .filter_map(|(at, heard)| heard.then_some(at))
                    .collect()
            };
            if before || reached.iter().any(|at| *at != player) {
                mixed.push((pad, button, reached));
            }
            table.button(pad, button, false);
        }
        // A stick counts once it was heard near its middle (`pad::Settle`).
        for axis in [GamepadAxis::LeftStickY, GamepadAxis::RightStickX] {
            table.axis(pad, axis, 0.1);
            table.axis(pad, axis, 1.0);
        }
        let sticks = table.sticks();
        for (at, pushed) in sticks.into_iter().enumerate() {
            if (pushed.0 > 0.5 && pushed.1 > 0.5) != (at == player)
                || (at != player && pushed != (0.0, 0.0))
            {
                mixed.push((pad, GamepadButton::LeftThumb, vec![at]));
            }
        }
        table.axis(pad, GamepadAxis::LeftStickY, 0.0);
        table.axis(pad, GamepadAxis::RightStickX, 0.0);
    }
    let order = players.clone();
    players.sort_unstable();
    check(
        alone && players == [0, 1, 2] && mixed.is_empty(),
        format!("the player of each controller {order:?}; what reached another player {mixed:?}"),
    )
}

/// One controller is the second player's, and the keyboard the first's. The
/// next one connected is the first player's.
fn one_pad() -> Result<String, String> {
    let mut table = Table::new(1);
    let waiting = table.seats(|seats| seats.lost());
    let pad = table.plug();
    let found = table.seats(|seats| seats.lost());
    table.button(pad, GamepadButton::South, true);
    let by_pad = table.held(Action::Jump);
    table.button(pad, GamepadButton::South, false);
    (table.app.world_mut().resource_mut::<ButtonInput<KeyCode>>()).press(KeyCode::Space);
    // The keyboard is read again at the frame's start, so the press is set
    // for a frame that does not read one.
    table.app.update();
    let by_key = table.held(Action::Jump);
    let next = table.plug();
    (table.app.world_mut().resource_mut::<ButtonInput<KeyCode>>()).release(KeyCode::Space);
    table.app.update();
    table.button(next, GamepadButton::South, true);
    let by_next = table.held(Action::Jump);
    check(
        waiting == Some(1)
            && found.is_none()
            && by_pad == [false, true]
            && by_key == [true, false]
            && by_next == [true, false],
        format!(
            "waits for a controller {waiting:?}, then {found:?}; who jumps by the controller \
             {by_pad:?}, by the keyboard {by_key:?}, by the next controller {by_next:?}"
        ),
    )
}

/// A further player's controller unplugged: the player is lost, holds
/// nothing, no other controller stands in, and has it again when it comes
/// back.
fn unplugged() -> Result<String, String> {
    let mut table = Table::new(1);
    let pads = [table.plug(), table.plug()];
    let entities = table.pads.clone();
    let own = pads
        .into_iter()
        .find(|pad| table.seats(|seats| seats.has(entities[*pad])))
        .ok_or("the second player has no controller")?;
    let other = pads[usize::from(own == pads[0])];
    table.button(own, GamepadButton::South, true);
    table.cable(own, false);
    let lost = table.seats(|seats| seats.lost());
    let after = table.held(Action::Jump);
    table.button(other, GamepadButton::South, true);
    let stands_in = table.held(Action::Jump);
    table.button(other, GamepadButton::South, false);
    table.cable(own, true);
    let back = table.seats(|seats| seats.lost());
    table.button(own, GamepadButton::South, true);
    let again = table.held(Action::Jump);
    check(
        lost == Some(1)
            && after == [false, false]
            && stands_in == [true, false]
            && back.is_none()
            && again == [false, true],
        format!(
            "unplugged {lost:?}, held then {after:?}, the other controller's {stands_in:?}; \
             back {back:?}, {again:?}"
        ),
    )
}

/// A new controller takes the place of the second player's lost one. The lost
/// one is the first player's when it comes back.
fn replaced() -> Result<String, String> {
    let mut table = Table::new(1);
    table.plug();
    table.cable(0, false);
    let lost = table.seats(|seats| seats.lost());
    table.plug();
    let found = table.seats(|seats| seats.lost());
    table.cable(0, true);
    let jumpers = table.jumpers();
    check(
        lost == Some(1) && found.is_none() && jumpers == [[true, false], [false, true]],
        format!("lost {lost:?}, with a new one {found:?}, then they play {jumpers:?}"),
    )
}

/// Of two controllers of one kind, each given to a player, one goes. The
/// other keeps its name and its player.
fn like_pads() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    for at in 0..2 {
        let pad = table.plug();
        let name = table.seats(|seats| {
            let name = (seats.names.values()).find(|name| name.ends_with(&format!("#{}", pad + 1)));
            name.cloned()
        });
        table.give(name.as_deref(), at);
    }
    let both = table.jumpers();
    table.cable(0, false);
    let lost = table.seats(|seats| seats.lost());
    table.button(1, GamepadButton::South, true);
    let held = table.held(Action::Jump);
    check(
        both == [[true, false], [false, true]] && lost.is_none() && held == [false, true],
        format!("both {both:?}; the first's gone, lost {lost:?}, the other plays {held:?}"),
    )
}

/// The second player has a controller that nobody gave them, and is given
/// another. They have it, and the first player has the one before. Once
/// they leave, the first player has both.
fn given_another() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    table.plug();
    table.plug();
    let before = table.jumpers();
    let other = table.seats(|seats| (seats.pads.iter()).find(|(_, at)| *at == 0).cloned());
    let (other, _) = other.ok_or("the first player has no controller")?;
    table.give(Some(&other), 1);
    let after = table.jumpers();
    table.seats(|seats| seats.set(&[]));
    table.app.update();
    table.app.update();
    let alone = table.jumpers();
    check(
        before == [[false, true], [true, false]]
            && after == [[true, false], [false, true]]
            && alone == [[true], [true]],
        format!("before {before:?}, given the other {after:?}, alone {alone:?}"),
    )
}

/// The first player's readers see no controller of a further player's, so
/// the menus, conversations and photo mode, which read every controller,
/// hear only the first player's.
fn no_menus_reached() -> Result<String, String> {
    let mut table = Table::new(1);
    let pad = table.plug();
    let mut seen = Vec::new();
    for button in [
        GamepadButton::Start,
        GamepadButton::East,
        GamepadButton::DPadUp,
    ] {
        table.button(pad, button, true);
        let world = table.app.world_mut();
        seen.push(world.query::<&Gamepad>().iter(world).count());
    }
    check(
        seen == [0, 0, 0],
        format!("controllers the first player's readers see {seen:?}"),
    )
}

/// With one player here, every controller is the first player's.
fn one_player() -> Result<String, String> {
    let mut table = Table::new(0);
    let mut heard = Vec::new();
    for _ in 0..2 {
        let pad = table.plug();
        table.button(pad, GamepadButton::South, true);
        heard.push(table.held(Action::Jump));
        table.button(pad, GamepadButton::South, false);
    }
    check(
        heard == [[true], [true]],
        format!("each controller's jump {heard:?}"),
    )
}

/// The Assign Controllers page shows every device and who has it, and marks
/// the one a button is held on. Two controllers of one kind have a number
/// each. What a row sets gives the device out, and Default gives none of
/// them to anybody. With one player it shows what was given.
fn devices_listed() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    for _ in 0..2 {
        table.plug();
    }
    let read = |table: &mut Table| {
        let world = table.app.world_mut();
        let mut seats = std::mem::take(&mut *world.resource_mut::<Seats>());
        let shown = devices_shown(&mut seats, world);
        world.insert_resource(seats);
        shown
    };
    let players = |shown: &ui::vm::SplitView| -> Vec<Option<usize>> {
        shown.devices.iter().map(|device| device.player).collect()
    };
    table.button(1, GamepadButton::South, true);
    let first = read(&mut table);
    table.button(1, GamepadButton::South, false);
    let names: Vec<&str> = (first.devices.iter())
        .map(|device| device.name.as_str())
        .collect();
    let pressed: Vec<bool> = first.devices.iter().map(|device| device.pressed).collect();
    let set = |table: &mut Table, key: &str, value: &str| {
        let world = table.app.world_mut();
        world.resource_mut::<Settings>().apply(key, value);
        table.app.update();
        table.app.update();
        players(&read(table))
    };
    let given = set(&mut table, &first.devices[2].setting, "2");
    // The second player's controller vibrates when its row is picked.
    let world = table.app.world_mut();
    world.insert_resource(crate::ui_view::UiIntents(vec![
        ui::intent::Intent::Vibrate(first.devices[2].setting.clone()),
    ]));
    table.app.update();
    let asked = table
        .app
        .world()
        .resource::<Messages<GamepadRumbleRequest>>();
    let shaken: BTreeSet<Entity> = (asked.iter_current_update_messages())
        .map(|request| match request {
            GamepadRumbleRequest::Add { gamepad, .. } | GamepadRumbleRequest::Stop { gamepad } => {
                *gamepad
            }
        })
        .collect();
    let shaken = shaken == BTreeSet::from([table.pads[1]]);
    table.seats(|seats| seats.set(&[]));
    table.app.update();
    let alone = players(&read(&mut table));
    let reset = set(&mut table, "reset", ui::screens::devices::NAME);
    check(
        names == [ui::strings::DEVICE_KEYS, "probe 1", "probe 2"]
            && players(&first) == [Some(0), Some(1), Some(0)]
            && pressed == [false, false, true]
            && given == [Some(0), Some(0), Some(1)]
            && shaken
            && alone == [None, None, Some(1)]
            && reset == [None; 3],
        format!(
            "{names:?} of players {:?}, a button held on {pressed:?}; given the other {given:?}; vibrates {shaken}; with one player {alone:?}, after Default {reset:?}",
            players(&first)
        ),
    )
}

/// What the splitscreen menus take of every frame: nothing worth measuring
/// while they are closed, and little with the Assign Controllers page open
/// and three controllers connected. The check fails at `MENU_TIME`.
fn devices_time() -> Result<String, String> {
    const RUNS: usize = 400;
    let mut table = Table::new(1).with_settings();
    for _ in 0..3 {
        table.plug();
    }
    let world = table.app.world_mut();
    let took = [false, true].map(|open| {
        let mut stack = ui::screen::Stack::new(ui::screens::open);
        if open {
            stack.open(ui::screens::devices::NAME, &ui::vm::ViewModel::default());
        }
        let vm = ui::vm::ViewModel::default();
        world.insert_resource(crate::ui_view::Ui::new(stack, None, vm, true));
        let mut took: Vec<std::time::Duration> = (0..RUNS)
            .map(|_| {
                let start = std::time::Instant::now();
                let ran = world.run_system_cached(show_devices);
                debug_assert!(ran.is_ok());
                start.elapsed()
            })
            .collect();
        took.sort();
        took[RUNS / 2]
    });
    let listed = (world.resource::<crate::ui_view::Ui>().vm.split.devices).len();
    check(
        listed == 4 && took.iter().all(|took| *took < MENU_TIME),
        format!("{listed} devices; closed and open {took:?}"),
    )
}

/// The owner's limit for a whole menu is 0.02 ms (2027-01-02). A slow machine
/// that runs the checks may take longer.
const MENU_TIME: std::time::Duration = std::time::Duration::from_micros(50);

impl Table {
    /// With settings kept in no file, as `give` changes them.
    fn with_settings(mut self) -> Table {
        self.app.insert_resource(Settings::defaults());
        self
    }

    fn give(&mut self, pad: Option<&str>, at: usize) {
        let mut settings = self.app.world_mut().resource_mut::<Settings>();
        let key = pad.map_or_else(|| KEYS.to_string(), |pad| format!("{DEVICE}{pad}"));
        settings.apply(&key, &(at + 1).to_string());
        // Given in the first frame, connected where it went in the next.
        self.app.update();
        self.app.update();
    }

    /// `Space`, down or up, as the window sends it.
    fn space(&mut self, down: bool) {
        self.key((KeyCode::Space, Key::Space), down);
    }

    /// A key, down or up, as the window sends it.
    fn key(&mut self, (key_code, logical_key): (KeyCode, Key), down: bool) {
        use bevy::input::ButtonState;
        let window = self.app.world_mut().spawn_empty().id();
        self.app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key,
            state: match down {
                true => ButtonState::Pressed,
                false => ButtonState::Released,
            },
            text: None,
            repeat: false,
            window,
        });
        self.app.update();
    }

    /// Every controller's name in the settings.
    fn names(&mut self) -> Vec<String> {
        self.seats(|seats| seats.pads.iter().map(|(name, _)| name.clone()).collect())
    }

    /// Who jumps by the jump button of each controller.
    fn jumpers(&mut self) -> Vec<Vec<bool>> {
        (0..self.pads.len())
            .map(|pad| {
                self.button(pad, GamepadButton::South, true);
                let held = self.held(Action::Jump);
                self.button(pad, GamepadButton::South, false);
                held
            })
            .collect()
    }
}

/// Each controller goes to any player it is given to, and the player who had
/// it has it no more. The next start of the game gives them out the same
/// way, and a controller held down as it changes hands is let go.
fn devices_given() -> Result<String, String> {
    let mut table = Table::new(3).with_settings();
    for _ in 0..4 {
        table.plug();
    }
    let names: Vec<String> =
        table.seats(|seats| (seats.pads.iter()).map(|(name, _)| name.clone()).collect());
    let wanted = [2, 0, 3, 1];
    table.button(0, GamepadButton::South, true);
    for (pad, at) in wanted.into_iter().enumerate() {
        table.give(Some(&names[pad]), at);
    }
    let let_go = table.held(Action::Jump) == [false; 4];
    table.button(0, GamepadButton::South, false);
    let of = |jumpers: Vec<Vec<bool>>| -> Vec<Vec<usize>> {
        let who = |held: Vec<bool>| (0..held.len()).filter(|at| held[*at]).collect();
        jumpers.into_iter().map(who).collect()
    };
    let now = of(table.jumpers());
    let settings = table.app.world().resource::<Settings>().clone();
    let mut again = Table::new(3);
    again.app.insert_resource(settings);
    for _ in 0..4 {
        again.plug();
    }
    let later = of(again.jumpers());
    let want: Vec<Vec<usize>> = wanted.into_iter().map(|at| vec![at]).collect();
    check(
        now == want && later == want && let_go,
        format!("given to {want:?}: {now:?}, at the next start {later:?}; let go {let_go}"),
    )
}

/// The keyboard given to the second player plays for them alone, and the
/// controller is the first player's. While the first player has no
/// controller the keyboard stays theirs, and the second player waits.
fn keyboard_given() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    table.give(None, 1);
    table.space(true);
    let kept = table.held(Action::Jump);
    table.space(false);
    let waits = table.seats(|seats| seats.lost());
    table.plug();
    let plays = table.seats(|seats| seats.lost());
    table.space(true);
    let by_key = table.held(Action::Jump);
    table.give(None, 0);
    let after = table.held(Action::Jump);
    table.space(false);
    table.give(None, 1);
    let by_pad = table.jumpers();
    check(
        kept == [true, false]
            && waits == Some(1)
            && plays.is_none()
            && by_key == [false, true]
            && after == [false, false]
            && by_pad == [[true, false]],
        format!(
            "with no controller the keyboard plays {kept:?} and player {waits:?} waits; with \
             one {plays:?}, the keyboard plays {by_key:?}, given back while held {after:?}, \
             the controller plays {by_pad:?}"
        ),
    )
}

/// "Keyboard and Mouse Only" leaves the first player their controller while
/// the second player has the keyboard. The second player, who never had a
/// controller, has settings of their own.
fn keyboard_only() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    table.app.insert_resource(InputDevices::KeysAndMouse);
    table.plug();
    table.give(None, 1);
    let plays = table.jumpers();
    let own = table.app.world().resource::<Settings>().has_own(1);
    check(
        plays == [[true, false]] && own,
        format!("the controller plays {plays:?}, the second player has settings {own}"),
    )
}

/// A second controller given to a player takes the place of the first one,
/// and plays for them when the first one is unplugged.
fn given_last() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    for _ in 0..3 {
        table.plug();
    }
    let names = table.names();
    table.give(Some(&names[0]), 1);
    let first = table.jumpers();
    table.give(Some(&names[1]), 1);
    let second = table.jumpers();
    check(
        first == [[false, true], [true, false], [true, false]]
            && second == [[true, false], [false, true], [true, false]],
        format!("each controller plays for {first:?}, after the second is given {second:?}"),
    )
}

/// A button that is reported in this frame, by a system that was added before
/// the controllers are given out, plays in the same frame.
fn same_frame() -> Result<String, String> {
    #[derive(Resource)]
    struct Sends(Entity);
    fn send(sends: Option<Res<Sends>>, mut events: MessageWriter<RawGamepadEvent>) {
        if let Some(sends) = sends {
            let event = RawGamepadButtonChangedEvent::new(sends.0, GamepadButton::South, 1.0);
            events.write(event.into());
        }
    }
    let mut table = Table::new(1);
    table.app.add_systems(PreUpdate, send.before(InputSystems));
    table.plug();
    let pad = table.pads[0];
    table.app.insert_resource(Sends(pad));
    table.app.update();
    let held = table.held(Action::Jump);
    check(held == [false, true], format!("the players jump {held:?}"))
}

/// The second player's right stick turns where their character looks. With
/// the orbit key held it turns their camera around the character instead. It
/// moves nothing of the first player's. What shakes the second player's
/// character shakes their controller alone.
fn own_view() -> Result<String, String> {
    use crate::camera_tune::{CameraTunePlugin, Orbit};
    use crate::pad::Rumble;
    use crate::player_screens::{OwnResources, Phase, PlayerScreensPlugin, fresh, kept};
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let mut arena = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?;
    let snapshot = arena.snapshot();
    let mut table = Table::new(1).with_settings();
    let presented = sim::Presented::shared(std::sync::Arc::new(snapshot.clone()));
    table
        .app
        .add_plugins((PlayerScreensPlugin, CameraTunePlugin))
        .insert_resource(crate::sim_host::PresentedSnapshot(presented, Vec::new()))
        .insert_resource(crate::sim_host::OwnSeat(Seat(0)))
        .insert_resource(crate::play_view::further::FurtherSeats(vec![Some(Seat(1))]))
        .add_message::<Rumble>()
        .add_message::<GamepadRumbleRequest>()
        .own_resource::<Messages<Rumble>>(fresh)
        .own_resource::<Orbit>(fresh)
        .further_systems(Phase::Input, |schedule| {
            schedule.add_systems(crate::camera_tune::steer.in_set(crate::camera_tune::Steered));
        })
        .further_systems(Phase::Screens, |schedule| {
            schedule.add_systems(crate::pad::rumble);
        });
    table.plug();
    table.plug();
    let second = (table.jumpers().iter())
        .position(|jumps| *jumps == [false, true])
        .ok_or("nobody gave the second player a controller")?;
    let frame = |table: &mut Table| {
        let passed = std::time::Duration::from_millis(16);
        (table.app.world_mut().resource_mut::<Time>()).advance_by(passed);
        table.app.update();
        table.seats(|seats| seats.turn(1, &snapshot, Some(Seat(1))));
        let look = table.seats(|seats| seats.players[0].as_ref()?.look);
        let orbit = kept(table.app.world_mut(), 1, |own| {
            own.get_resource::<Orbit>().map(|orbit| orbit.yaw)
        });
        let first = table.app.world().resource::<Orbit>().yaw;
        (
            look.map_or(0.0, |look| look.yaw),
            orbit.flatten().unwrap_or(0.0),
            first,
        )
    };
    frame(&mut table);
    let start = frame(&mut table);
    // A stick counts once it was heard at rest (`pad::settle`).
    table.axis(second, GamepadAxis::RightStickX, 0.1);
    table.axis(second, GamepadAxis::RightStickX, 0.0);
    table.axis(second, GamepadAxis::RightStickX, 1.0);
    frame(&mut table);
    let turned = frame(&mut table);
    kept(table.app.world_mut(), 1, |own| {
        let mut orbit = own.resource_mut::<Orbit>();
        orbit.free = true;
    });
    let with = crate::pad::PadMap::defaults().modifier();
    table.button(second, with, true);
    table.button(second, GamepadButton::DPadLeft, true);
    let held = frame(&mut table);
    let around = frame(&mut table);
    let shake = Rumble {
        strong: 1.0,
        weak: 0.0,
        seconds: 0.1,
    };
    kept(table.app.world_mut(), 1, |own| {
        own.resource_mut::<Messages<Rumble>>().write(shake);
    });
    table.app.update();
    let shaken: Vec<Entity> = (table.app.world_mut())
        .resource_mut::<Messages<GamepadRumbleRequest>>()
        .drain()
        .map(|request| request.gamepad())
        .collect();
    check(
        turned.0 < start.0
            && turned.1 == 0.0
            && around.1 != held.1
            && around.0 == held.0
            && [start, turned, held, around].iter().all(|at| at.2 == 0.0)
            && shaken == [table.pads[second]],
        format!(
            "the second player's look, their orbit and the first player's: {start:?}, with the \
             stick {turned:?}, with the key as well {held:?} and {around:?}; controllers \
             shaken {shaken:?} of {:?}",
            table.pads
        ),
    )
}

/// The second player's Start button opens the menu on their own screens and
/// nowhere else, and their stick then turns no view. The first player's Start
/// button opens nothing for the second. A camera chosen on the second player's
/// screens is theirs alone, and a setting of the window is for everybody.
fn own_menu() -> Result<String, String> {
    use crate::player_screens::{Forwarded, OwnResources, Phase, PlayerScreensPlugin, kept};
    use crate::ui_view::{Ui, UiIntents, UiOpen};
    use ui::intent::Intent;
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let snapshot = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?
        .snapshot();
    let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
    let first = Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        false,
    );
    let mut table = Table::new(1).with_settings();
    (table.app)
        .add_plugins(PlayerScreensPlugin)
        .insert_resource(crate::sim_host::PresentedSnapshot(presented, Vec::new()))
        .insert_resource(crate::sim_host::OwnSeat(Seat(0)))
        .insert_resource(crate::play_view::further::FurtherSeats(vec![Some(Seat(1))]))
        .insert_resource(Settings::defaults().duel())
        .insert_resource(first)
        .init_resource::<UiIntents>()
        .init_resource::<UiOpen>()
        .further_systems(Phase::Screens, |schedule| {
            schedule.add_systems(crate::settings::apply_own);
        });
    crate::ui_view::further::screens_probe(&mut table.app);
    table.plug();
    table.plug();
    let second = (table.jumpers().iter())
        .position(|jumps| *jumps == [false, true])
        .ok_or("nobody gave the second player a controller")?;
    // Which players have a menu open, and which of them play knows of.
    let open = |table: &mut Table| {
        let of = |own: &mut World| {
            let stack = own.resource::<Ui>().stack.is_open();
            (stack, own.resource::<UiOpen>().0)
        };
        let world = table.app.world_mut();
        [of(world).0, of(world).1]
            .into_iter()
            .chain(kept(world, 1, of).into_iter().flat_map(|(a, b)| [a, b]))
            .collect::<Vec<bool>>()
    };
    let mut seen = Vec::new();
    for pad in [1 - second, second, second] {
        table.button(pad, GamepadButton::Start, true);
        table.button(pad, GamepadButton::Start, false);
        seen.push(open(&mut table));
        // No screen has a layout here, so an open one is closed by hand.
        if pad == second {
            kept(table.app.world_mut(), 1, |own| {
                own.resource_mut::<Ui>().stack.clear();
            });
            table.app.update();
        }
    }
    kept(table.app.world_mut(), 1, |own| {
        let sets = [
            ("camera.view", "first"),
            (crate::split_views::SIDE_BY_SIDE, "true"),
        ];
        let sets = sets.map(|(key, value)| Intent::Setting(key.into(), value.into()));
        own.resource_mut::<UiIntents>().0.extend(sets);
    });
    table.app.update();
    let settings = table.app.world().resource::<Settings>();
    let views = [0, 1].map(|at| settings.of_player(at).first_person());
    let everybody = [
        table.app.world().resource::<Forwarded>().0.len(),
        table.app.world().resource::<UiIntents>().0.len(),
    ];
    let closed = vec![false; 4];
    let theirs = vec![false, false, true, true];
    check(
        seen == [closed, theirs.clone(), theirs] && views == [false, true] && everybody == [1, 0],
        format!(
            "open for the first and for the second player, after the first's Start button and \
             twice after the second's: {seen:?}; first person for each {views:?}; for \
             everybody {everybody:?}"
        ),
    )
}

/// In a conversation that fills the window, the player it listens to answers
/// with their own controller, and the other player's picks nothing. The same
/// goes for a computer's camera picture. The button that answered does
/// nothing in play once the conversation is over, until it is let go.
fn own_answers() -> Result<String, String> {
    use crate::dialogue_view::{ReplyInput, Watching};
    use crate::player_screens::{PlayerScreensPlugin, kept};
    use crate::ui_view::{Ui, UiIntents};
    use sim::action::Action as Asked;
    use sim::script::dialogue::Pick;
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let quiet = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?
        .snapshot();
    let body = |seat| quiet.body(Seat(seat)).map_or(u32::MAX, |body| body.id.0);
    let present = |listener: Option<u32>| {
        let mut snapshot = quiet.clone();
        let talk = listener.map(crate::combat_modes::probe_talk);
        snapshot.talk.conversations.extend(talk);
        let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
        crate::sim_host::PresentedSnapshot(presented, Vec::new())
    };
    let first = Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        false,
    );
    let mut table = Table::new(1).with_settings();
    (table.app)
        .add_plugins(PlayerScreensPlugin)
        .insert_resource(present(None))
        .insert_resource(crate::sim_host::OwnSeat(Seat(0)))
        .insert_resource(crate::play_view::further::FurtherSeats(vec![Some(Seat(1))]))
        .insert_resource(Settings::defaults().duel())
        .insert_resource(first)
        .init_resource::<ReplyInput>()
        .init_resource::<Watching>()
        .init_resource::<crate::split_talk::Chooser>()
        .init_resource::<crate::swallow::Swallowed>()
        .init_resource::<crate::loot::Outgoing>()
        .init_resource::<UiIntents>()
        .add_systems(
            Update,
            (crate::dialogue_view::answers(), crate::terminal::answers()).chain(),
        );
    table.plug();
    table.plug();
    let second = (table.jumpers().iter())
        .position(|jumps| *jumps == [false, true])
        .ok_or("nobody gave the second player a controller")?;
    // What each player picked since this was last asked.
    let picked = |table: &mut Table| {
        let world = table.app.world_mut();
        let of_first = world.resource_mut::<ReplyInput>().pick.take();
        let asked = kept(world, 1, |own| {
            own.get_resource_mut::<crate::loot::Outgoing>()
                .map(|mut asked| std::mem::take(&mut asked.0))
        });
        let of_second = (asked.flatten().into_iter().flatten()).find_map(|asked| match asked {
            Asked::DialogPick(pick) => Some(pick),
            _ => None,
        });
        [of_first, of_second]
    };
    let mut seen = Vec::new();
    for feed in [false, true] {
        for listener in [0, 1] {
            let app = &mut table.app;
            app.insert_resource(present(Some(body(listener))));
            app.world_mut().resource_mut::<Ui>().vm.camera_feed = feed;
            app.update();
            for pad in [1 - second, second] {
                table.button(pad, GamepadButton::South, true);
                seen.push(picked(&mut table));
                table.button(pad, GamepadButton::South, false);
            }
        }
    }
    let skip = Some(Pick::Skip);
    let none = [None, None];
    let wanted = [[skip, None], none, none, [None, skip]];
    // The second player ends it with A, which makes them jump in play.
    table.button(second, GamepadButton::South, true);
    table.app.insert_resource(present(None));
    table.app.update();
    table.app.update();
    let held = table.held(Action::Jump);
    table.button(second, GamepadButton::South, false);
    table.button(second, GamepadButton::South, true);
    let again = table.held(Action::Jump);
    check(
        seen == [wanted, wanted].concat() && held == [false, false] && again == [false, true],
        format!(
            "what each player picked as the first and then the second pressed A, while the \
             first and then the second chooses, and the same on a camera's picture: {seen:?}; \
             who jumps after it {held:?}, and on the next press {again:?}"
        ),
    )
}

/// The second player's computer is on a camera's picture in their own part of
/// the window. Their A button skips it, and the first player's does nothing
/// to it. Neither picks anything for the first player.
fn own_terminal() -> Result<String, String> {
    use crate::dialogue_view::ReplyInput;
    use crate::player_screens::{OwnResources, Phase, PlayerScreensPlugin, fresh, kept};
    use crate::ui_view::{Ui, UiIntents};
    use sim::action::Action as Asked;
    use sim::script::dialogue::Pick;
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let mut snapshot = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?
        .snapshot();
    let present = |snapshot| {
        let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
        crate::sim_host::PresentedSnapshot(presented, Vec::new())
    };
    let quiet = present(snapshot.clone());
    let user = (snapshot.body(Seat(1))).ok_or("the second player has no body")?;
    let talk = sim::script::dialogue::Conversation {
        party: false,
        ..crate::combat_modes::probe_talk(user.id.0)
    };
    snapshot.talk.conversations.push(talk);
    let first = Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        false,
    );
    let mut table = Table::new(1).with_settings();
    (table.app)
        .add_plugins(PlayerScreensPlugin)
        .insert_resource(quiet)
        .insert_resource(crate::sim_host::OwnSeat(Seat(0)))
        .insert_resource(crate::play_view::further::FurtherSeats(vec![Some(Seat(1))]))
        .insert_resource(Settings::defaults().duel())
        .insert_resource(first)
        .init_resource::<ReplyInput>()
        .init_resource::<crate::split_talk::Chooser>()
        .init_resource::<crate::swallow::Swallowed>()
        .init_resource::<crate::loot::Outgoing>()
        .init_resource::<UiIntents>()
        .own_resource::<ReplyInput>(fresh)
        .add_systems(
            Update,
            (crate::split_talk::find, crate::terminal::answers()).chain(),
        )
        .further_systems(Phase::Screens, |schedule| {
            schedule.add_systems(crate::terminal::own_answers());
        });
    table.plug();
    table.plug();
    let second = (table.jumpers().iter())
        .position(|jumps| *jumps == [false, true])
        .ok_or("nobody gave the second player a controller")?;
    table.app.insert_resource(present(snapshot));
    table.app.update();
    kept(table.app.world_mut(), 1, |own| {
        own.resource_mut::<Ui>().vm.camera_feed = true;
    });
    let mut seen = Vec::new();
    for pad in [1 - second, second] {
        table.button(pad, GamepadButton::South, true);
        let world = table.app.world_mut();
        let of_first = world.resource_mut::<ReplyInput>().pick.take();
        let asked = kept(world, 1, |own| {
            std::mem::take(&mut own.resource_mut::<crate::loot::Outgoing>().0)
        });
        let of_second = (asked.into_iter().flatten()).find_map(|asked| match asked {
            Asked::DialogPick(pick) => Some(pick),
            _ => None,
        });
        seen.push([of_first, of_second]);
        table.button(pad, GamepadButton::South, false);
    }
    check(
        seen == [[None, None], [None, Some(Pick::Skip)]],
        format!("what each player picked as the first and then the second pressed A: {seen:?}"),
    )
}

/// The key for first or third person changes the camera of the player who
/// pressed it, in their own settings, and nobody else's.
fn view_key() -> Result<String, String> {
    let mut table = Table::new(1).with_settings();
    table.plug();
    table.give(None, 1);
    let mut views = Vec::new();
    for _ in 0..3 {
        let settings = table.app.world().resource::<Settings>();
        views.push([0, 1].map(|at| settings.of_player(at).first_person()));
        table.key((KeyCode::F1, Key::F1), true);
        table.key((KeyCode::F1, Key::F1), false);
    }
    check(
        views == [[false, false], [false, true], [false, false]],
        format!("first person for each player before, after one press and after two: {views:?}"),
    )
}
