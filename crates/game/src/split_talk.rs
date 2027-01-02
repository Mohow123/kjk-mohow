//! Who chooses in a conversation that fills the whole window of several
//! players on one machine.
//!
//! The first player's screens show such a conversation, and a computer's
//! screen is one too. The simulation takes answers only from its listener
//! (`sim::script::dialogue::OneScreen`). Where that is a further player's
//! character, this player's own devices move the screens here, and what they
//! pick goes to the host as theirs. The first player's devices then pick
//! nothing.

use bevy::prelude::*;
use sim::{Seat, Snapshot};

use crate::dialogue_view::ReplyInput;
use crate::play_view::further::FurtherSeats;
use crate::player_screens::with_devices;
use crate::sim_host::PresentedSnapshot;
use crate::split_input::Seats;

/// The further player who chooses in the conversation on the window (1 for
/// the second player), and their seat. None while the first player does, or
/// while there is none.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chooser(pub(crate) Option<(usize, Seat)>);

/// The further player whose character the conversation of everybody listens
/// through.
fn chooser(snapshot: &Snapshot, further: &FurtherSeats) -> Option<(usize, Seat)> {
    let listener = snapshot.talk.party()?.listener;
    (1..)
        .zip(&further.0)
        .filter_map(|(at, seat)| Some((at, (*seat)?)))
        .find(|(_, seat)| (snapshot.body(*seat)).is_some_and(|body| body.id.0 == listener.0))
}

/// Finds who chooses now. Tells each further player's own input whether they
/// are in a conversation, so that a button they answer with does nothing in
/// play until it is let go (`pad::sample`).
pub(crate) fn find(
    presented: Option<Res<PresentedSnapshot>>,
    further: Option<Res<FurtherSeats>>,
    seats: Option<ResMut<Seats>>,
    mut now: ResMut<Chooser>,
) {
    let found = (|| {
        let (further, mut seats) = (further?, seats?);
        if further.0.iter().all(Option::is_none) {
            return None;
        }
        let snapshot = presented.as_ref()?.0.current();
        let seats = seats.bypass_change_detection();
        for (at, seat) in (1..).zip(&further.0) {
            let talks = seat.is_some_and(|seat| snapshot.talk_for(seat).is_some());
            if let Some(own) = seats.world_mut(at) {
                own.get_resource_or_init::<ReplyInput>().active = talks;
            }
        }
        // A player with no devices here answers by their script.
        chooser(snapshot, &further).filter(|(at, _)| seats.world(*at).is_some())
    })();
    if now.0 != found {
        now.0 = found;
    }
}

/// Whether the first player's devices move the conversation on the window.
pub(crate) fn first_chooses(chooser: Option<Res<Chooser>>) -> bool {
    !another_chooses(chooser)
}

pub(crate) fn another_chooses(chooser: Option<Res<Chooser>>) -> bool {
    chooser.is_some_and(|chooser| chooser.0.is_some())
}

/// Runs `answer`, which reads what the first player presses, with what the
/// player who chooses presses. Their pick goes to the host from their seat.
pub(crate) fn answers<M: 'static>(
    world: &mut World,
    answer: impl IntoSystem<(), (), M> + Clone + 'static,
) {
    let Some((at, _)) = world
        .get_resource::<Chooser>()
        .and_then(|chooser| chooser.0)
    else {
        return;
    };
    with_devices(world, at, |world| {
        if let Err(why) = world.run_system_cached(answer) {
            debug!(target: "dialogue", "the answer of player {}: {why}", at + 1);
        }
        let pick = (world.get_resource_mut::<ReplyInput>()).and_then(|mut input| input.pick.take());
        if let Some((pick, mut outgoing)) =
            pick.zip(world.get_resource_mut::<crate::loot::Outgoing>())
        {
            outgoing.0.push(sim::action::Action::DialogPick(pick));
        }
    });
}
