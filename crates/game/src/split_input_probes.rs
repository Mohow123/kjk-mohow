//! The probes of `split_input`: two players on one machine, each heard
//! through their own devices alone.

use bevy::input::keyboard::KeyCode;

use super::*;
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
