//! The Assign Screens page (`arrow_list`), opened from the Splitscreen
//! Settings page. It says which part of the screen each player has.
//!
//! The first row says for how many players the rows below it are: two, three
//! or four. Each number of players has an arrangement of its own, which the
//! settings keep (`setting`). During a splitscreen game the page opens with
//! the number that play.
//!
//! Two players have a half each, and four a quarter each. Three have the top
//! half and the two quarters below it. With the setting
//! `options::SPLIT_THREE_EQUAL` they have a quarter each, two above and one in
//! the middle below them. A player who takes a part that somebody has changes
//! places with them, so that nobody is left without a part and no two players
//! have the same one.

use crate::arrow_list::{ArrowList, Rows};
use crate::intent::{GuiSound, Intent};
use crate::paint::Row;
use crate::screens::options::{SPLIT_SIDE_BY_SIDE, SPLIT_THREE_EQUAL};
use crate::strings;
use crate::vm::ViewModel;

/// The page's name.
pub const NAME: &str = "options_places";

/// How many players can share the screen.
const FEWEST: usize = 2;
const MOST: usize = 4;

/// The settings that keep the arrangements of two, three and four players. A
/// value has a digit for each player in order, which is the number of their
/// part (`of`).
pub const SETTINGS: [&str; 3] = [
    "display.split_places_2",
    "display.split_places_3",
    "display.split_places_4",
];

/// The one of `SETTINGS` for `players` players.
pub fn setting(players: usize) -> &'static str {
    SETTINGS[players.clamp(FEWEST, MOST) - FEWEST]
}

/// The part of the screen that each of `players` players has, as the value
/// `text` of their setting says: 0 for the top left one, then to the right,
/// then down. Without a value, or with one that gives two players the same
/// part or a part that is not there, the first player has the first part, the
/// second the second, and so on.
pub fn of(players: usize, text: Option<&str>) -> Vec<usize> {
    let read: Vec<usize> = (text.unwrap_or_default().chars())
        .filter_map(|digit| (digit.to_digit(10)? as usize).checked_sub(1))
        .collect();
    let apart =
        (read.iter().enumerate()).all(|(at, part)| *part < players && !read[..at].contains(part));
    if apart && read.len() == players {
        read
    } else {
        (0..players).collect()
    }
}

/// What the setting keeps for `places`.
fn kept(places: &[usize]) -> String {
    places.iter().map(|part| (part + 1).to_string()).collect()
}

fn on(vm: &ViewModel, key: &str) -> bool {
    vm.settings.get(key).is_some_and(|on| on == "true")
}

/// The Assign Screens page.
pub type Places = ArrowList<Parts>;

#[derive(Default)]
pub struct Parts {
    /// The number of players chosen on the first row. None until somebody
    /// changes it.
    players: Option<usize>,
}

impl Parts {
    /// For how many players the page shows the parts.
    fn players(&self, vm: &ViewModel) -> usize {
        let now = if vm.split.playing {
            vm.split.players.clamp(FEWEST, MOST)
        } else {
            FEWEST
        };
        self.players.unwrap_or(now)
    }

    fn places(&self, vm: &ViewModel) -> Vec<usize> {
        let players = self.players(vm);
        let text = vm.settings.get(setting(players));
        of(players, text.map(String::as_str))
    }
}

impl Rows for Parts {
    const NAME: &'static str = NAME;
    const TITLE: &'static str = strings::PLACES;
    const HELP: &'static str = strings::PLACES_HELP;

    fn turn(&mut self, vm: &ViewModel, index: usize, back: bool, out: &mut Vec<Intent>) {
        let next = |at: usize, count: usize| (at + if back { count - 1 } else { 1 }) % count;
        let Some(player) = index.checked_sub(1) else {
            let at = self.players(vm) - FEWEST;
            self.players = Some(FEWEST + next(at, MOST - FEWEST + 1));
            out.push(Intent::Sound(GuiSound::Clicked));
            return;
        };
        let mut places = self.places(vm);
        let players = places.len();
        let Some(&had) = places.get(player) else {
            return;
        };
        let wanted = next(had, players);
        if let Some(other) = places.iter().position(|part| *part == wanted) {
            places[other] = had;
        }
        places[player] = wanted;
        out.push(Intent::Sound(GuiSound::Clicked));
        out.push(Intent::Setting(setting(players).into(), kept(&places)));
    }

    fn rows(&self, vm: &ViewModel) -> Vec<Row> {
        let places = self.places(vm);
        let named = match places.len() {
            2 if on(vm, SPLIT_SIDE_BY_SIDE) => &strings::PLACES_BESIDE[..],
            2 => &strings::PLACES_STACKED[..],
            3 if on(vm, SPLIT_THREE_EQUAL) => &strings::PLACES_EQUAL[..],
            3 => &strings::PLACES_WIDE_TOP[..],
            _ => &strings::PLACES_QUARTERS[..],
        };
        let players = strings::option(strings::PLACES_PLAYERS, &places.len().to_string());
        let each = (places.iter().enumerate())
            .map(|(at, part)| strings::option(&strings::player(at + 1), named[*part]));
        std::iter::once(players)
            .chain(each)
            .map(|text| Row {
                text,
                arrows: true,
                ..Row::default()
            })
            .collect()
    }
}

/// What the story stage shows: a game of four, in which the first and the
/// last player have changed places.
pub(super) fn stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    vm.split.players = MOST;
    vm.split.playing = true;
    vm.settings.insert(setting(MOST).into(), "4231".into());
    Ok(())
}
