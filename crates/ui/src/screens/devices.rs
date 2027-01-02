//! The Assign Controllers page, a list on the feedback page's layout opened
//! from the Splitscreen Settings page. It has one row for the keyboard with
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
//! a device somebody has used (`DeviceView::used`). Without one, the row
//! changes nothing.
//!
//! What a row sets is the device's setting (`DeviceView::setting`), which
//! holds the player's number. Default clears them all, and the game then
//! gives the devices out by itself.

use fmt_odyssey::gui::Control;

use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::{DeviceView, ViewModel};

/// The page's name.
pub const NAME: &str = "options_devices";

const LIST: &str = "LB_OPTIONS";

/// The Assign Controllers page.
#[derive(Default)]
pub struct Devices {
    focus: Option<String>,
    /// The row last pointed at.
    row: usize,
    /// The part of that row the pointer was last on (`paint::ROW_MINUS`).
    part: usize,
}

/// The number of the player after the one who has `device` (`back`: before),
/// 1 for the first. The first player comes after the last one, and after
/// nobody.
fn next_player(vm: &ViewModel, device: &DeviceView, back: bool) -> usize {
    let players = vm.split.players.max(1);
    match (device.player, back) {
        (None, false) => 1,
        (None, true) => players,
        (Some(at), false) => (at + 1) % players + 1,
        (Some(at), true) => (at + players - 1) % players + 1,
    }
}

/// The controller of row `index` vibrates, and so says which one it is. The
/// keyboard cannot.
fn vibrate(vm: &ViewModel, index: usize, out: &mut Vec<Intent>) {
    if let Some(device) = vm.split.devices.get(index).filter(|device| device.vibrates) {
        out.push(Intent::Vibrate(device.setting.clone()));
    }
}

/// Gives the device of row `index` to the next player, or to the one before
/// (`back`). False when it stays where it is.
fn give(vm: &ViewModel, index: usize, back: bool, out: &mut Vec<Intent>) -> bool {
    let Some(device) = vm.split.devices.get(index) else {
        return false;
    };
    let player = next_player(vm, device, back);
    let Ok(exchanged) = exchanged(vm, index, player - 1) else {
        return false;
    };
    out.push(Intent::Sound(GuiSound::Clicked));
    for (setting, player) in std::iter::once((&device.setting, player)).chain(exchanged) {
        out.push(Intent::Setting(setting.clone(), player.to_string()));
    }
    true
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

fn rows(vm: &ViewModel) -> Vec<Row> {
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

fn words(text: &str) -> ControlState {
    ControlState {
        text: Some(strings::bytes(text)),
        ..ControlState::default()
    }
}

impl Screen for Devices {
    fn accept(&self) -> Option<&str> {
        Some("BTN_BACK")
    }

    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "optfeedback"
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LBL_TITLE" => words(strings::DEVICES),
            "LB_DESC" => words(strings::DEVICES_HELP),
            LIST => ControlState {
                list: Some(ListView {
                    rows: rows(vm),
                    ..ListView::default()
                }),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_BACK" => out.push(Intent::Close),
            "BTN_DEFAULT" => out.push(Intent::Setting("reset".into(), NAME.into())),
            _ => {}
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list == LIST {
            match self.part {
                crate::paint::ROW_MINUS => _ = give(vm, index, true, out),
                crate::paint::ROW_PLUS => _ = give(vm, index, false, out),
                _ => vibrate(vm, index, out),
            }
        }
    }

    fn select_cell(&mut self, list: &str, _: usize, part: usize, _: &ViewModel) {
        if list == LIST {
            self.part = part;
        }
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == LIST {
            ListMode::Instant
        } else {
            ListMode::Select
        }
    }

    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let back = match key {
            Key::Left => true,
            Key::Right => false,
            _ => return false,
        };
        self.focus.as_deref() == Some(LIST) && give(vm, self.row, back, out)
    }

    fn scrolls(&self) -> Option<&str> {
        Some("LB_DESC")
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == LIST {
            self.row = index;
        }
    }

    fn fit_read(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        _: crate::skin::Source,
    ) {
        crate::screens::options::fit_rows(gui, textures, LIST);
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }
}

/// What the story stage shows: the keyboard, and two controllers of one
/// kind, a button held on the second.
pub(super) fn stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    let device = |name: &str, player, pressed| DeviceView {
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
