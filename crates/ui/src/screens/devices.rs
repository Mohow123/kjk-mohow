//! The Assign Controllers page (`arrow_list`), opened from the Splitscreen
//! Settings page. It has one row for the keyboard with
//! the mouse and one for each controller connected (`ViewModel::split`), and
//! each row says which player has that device. Left and Right, and the
//! arrows at the row's ends, give the device to another player.
//!
//! Two controllers of one kind are told apart in two ways. Activating a
//! controller's row makes that controller vibrate in its player's hands. The
//! box beside a device is ticked while a button on it is held down.
//!
//! No player can lock themselves out. The main menu hears every controller
//! (`game::split_input`). During a splitscreen game, a player who gives away
//! their only device gets one of the other player's in exchange. It must be
//! a device somebody has used (`DeviceView::used`). A player without one is
//! passed over, and when nobody has one the row changes nothing.
//!
//! What a row sets is the device's setting (`DeviceView::setting`), which
//! holds the player's number. Default clears them all, and the game then
//! gives the devices out by itself.

use crate::arrow_list::{ArrowList, Rows};
use crate::intent::{GuiSound, Intent};
use crate::paint::Row;
use crate::strings;
use crate::vm::ViewModel;

/// The page's name.
pub const NAME: &str = "options_devices";

/// The Assign Controllers page.
pub type Devices = ArrowList<Owners>;

#[derive(Default)]
pub struct Owners;

/// The player after `at` (`back`: before), 0 for the first. The first player
/// comes after the last one, and after nobody.
fn next_player(players: usize, at: Option<usize>, back: bool) -> usize {
    match (at, back) {
        (None, false) => 0,
        (None, true) => players - 1,
        (Some(at), false) => (at + 1) % players,
        (Some(at), true) => (at + players - 1) % players,
    }
}

/// The controller of row `index` vibrates, and so says which one it is. The
/// keyboard cannot.
fn vibrate(vm: &ViewModel, index: usize, out: &mut Vec<Intent>) {
    if let Some(device) = vm.split.devices.get(index).filter(|device| device.vibrates) {
        out.push(Intent::Vibrate(device.setting.clone()));
    }
}

/// Gives the device of row `index` to the next player who can have it, or to
/// the one before (`back`).
fn give(vm: &ViewModel, index: usize, back: bool, out: &mut Vec<Intent>) {
    let Some(device) = vm.split.devices.get(index) else {
        return;
    };
    let players = vm.split.players.max(1);
    let mut to = next_player(players, device.player, back);
    for _ in 0..players {
        if device.player == Some(to) {
            return;
        }
        if let Ok(exchanged) = exchanged(vm, index, to) {
            out.push(Intent::Sound(GuiSound::Clicked));
            for (setting, player) in std::iter::once((&device.setting, to + 1)).chain(exchanged) {
                out.push(Intent::Setting(setting.clone(), player.to_string()));
            }
            return;
        }
        to = next_player(players, Some(to), back);
    }
}

/// The device that the player who has device `index` gets when it goes to
/// player `to` (0 for the first) and it was their only one, with that
/// player's number. `Err` when it would leave them with nothing to play
/// with.
fn exchanged(vm: &ViewModel, index: usize, to: usize) -> Result<Option<(&String, usize)>, ()> {
    let devices = &vm.split.devices;
    let Some(from) = devices[index].player.filter(|from| *from != to) else {
        return Ok(None);
    };
    let of = |player: usize| {
        (devices.iter().enumerate())
            .filter(move |(at, device)| {
                *at != index && device.used && device.player == Some(player)
            })
            .map(|(_, device)| device)
    };
    if !vm.split.playing || of(from).next().is_some() {
        return Ok(None);
    }
    (of(to).last())
        .map(|device| Some((&device.setting, from + 1)))
        .ok_or(())
}

impl Rows for Owners {
    const NAME: &'static str = NAME;
    const TITLE: &'static str = strings::DEVICES;
    const HELP: &'static str = strings::DEVICES_HELP;

    fn rows(&self, vm: &ViewModel) -> Vec<Row> {
        (vm.split.devices.iter())
            .map(|device| {
                let player = match device.player {
                    Some(at) => strings::player(at + 1),
                    None => strings::DEVICE_AUTOMATIC.to_string(),
                };
                Row {
                    text: strings::option(&device.name, &player),
                    checked: device.pressed,
                    arrows: true,
                    ..Row::default()
                }
            })
            .collect()
    }

    fn turn(&mut self, vm: &ViewModel, index: usize, back: bool, out: &mut Vec<Intent>) {
        give(vm, index, back, out);
    }

    fn activate(&mut self, vm: &ViewModel, index: usize, out: &mut Vec<Intent>) {
        vibrate(vm, index, out);
    }
}

/// What the story stage shows: the keyboard, and two controllers of one
/// kind, a button held on the second.
pub(super) fn stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    let device = |name: &str, player, pressed| crate::vm::DeviceView {
        setting: format!("device.{name}"),
        name: name.to_string(),
        player,
        pressed,
        used: true,
        vibrates: name != strings::DEVICE_KEYS,
    };
    vm.split = crate::vm::SplitView {
        players: 2,
        playing: true,
        devices: vec![
            device(strings::DEVICE_KEYS, Some(0), false),
            device("Xbox Wireless Controller 1", Some(0), false),
            device("Xbox Wireless Controller 2", Some(1), true),
        ],
    };
    Ok(())
}
