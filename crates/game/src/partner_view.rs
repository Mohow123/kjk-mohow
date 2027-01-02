//! Where the other players of a splitscreen game are, as each player's view
//! shows it: an arrow at the side to one who is off the screen, and a number
//! over the head of one who is on it (`ui::screens::hud::partner`).
//!
//! The setting "Partner arrow" of the player whose view it is turns both off.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::{EntityState, Seat, Snapshot};
use ui::vm::PartnerView;

use crate::cast::BodyRoots;
use crate::play_view::further::FurtherSeats;
use crate::player_screens::{OwnCamera, OwnResources, Phase};
use crate::scene::{RenderOrigin, to_bevy_world};
use crate::sim_host::{OwnSeat, PresentedSnapshot};
use crate::target_view::{ArrowState, TargetViewUpdated, arrow_to, share_of_view};
use crate::ui_view::{Floated, Ui};

/// How far over a player's feet the arrow points, and how far over them
/// their number stands (metres).
const MIDDLE: f32 = 1.0;
const OVER_HEAD: f32 = 2.0;

pub(crate) struct PartnerViewPlugin;

impl Plugin for PartnerViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            show.after(TargetViewUpdated)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(Floated)
                .run_if(resource_exists::<Ui>),
        )
        .further_systems(Phase::View, |schedule| {
            schedule.add_systems(show.after(TargetViewUpdated).before(Floated));
        });
    }
}

/// The bodies of the players other than `own`, each with its seat.
pub(crate) fn others(snapshot: &Snapshot, own: Seat) -> impl Iterator<Item = (Seat, &EntityState)> {
    (0..snapshot.seats())
        .map(Seat)
        .filter(move |seat| *seat != own)
        .filter_map(|seat| Some((seat, snapshot.body(seat)?)))
}

fn show(
    cameras: OwnCamera,
    (presented, own, further): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<FurtherSeats>>,
    ),
    (roots, places): (Option<Res<BodyRoots>>, Query<&GlobalTransform>),
    origin: Option<Res<RenderOrigin>>,
    mut ui: ResMut<Ui>,
    mut kept: Local<BTreeMap<u8, ArrowState>>,
) {
    let several = further.is_some_and(|seats| seats.0.iter().any(Option::is_some));
    let shows = several && ui::draw::partner_arrow(&ui.vm.settings);
    let Some((presented, own)) = presented.zip(own).filter(|_| shows) else {
        kept.clear();
        if !ui.vm.partners.is_empty() {
            ui.vm.partners.clear();
        }
        return;
    };
    let ui = &mut *ui;
    ui.vm.partners.clear();
    let Some((eye, camera)) = cameras.get() else {
        return;
    };
    let (tokens, game) = (ui.assets.as_ref()).map_or_else(
        || (&**ui::tokens::UiTokens::embedded(), vfs::Game::Kotor1),
        |assets| (assets.tokens(), assets.game),
    );
    let snapshot = presented.0.current();
    let me = snapshot.body(own.0).map(|me| Vec3::from_array(me.position));
    for (seat, body) in others(snapshot, own.0) {
        // Where the character is drawn now, between two steps of the sim.
        let drawn = (roots.as_deref())
            .and_then(|roots| places.get(*roots.0.get(&body.id)?).ok())
            .map(GlobalTransform::translation);
        let stands = Vec3::from_array(body.position);
        let feet = drawn.unwrap_or_else(|| to_bevy_world(stands, origin.as_deref()));
        let state = kept.entry(seat.0).or_default();
        let arrow = arrow_to(feet + Vec3::Y * MIDDLE, (eye, camera), state);
        let over = (arrow.is_none())
            .then(|| share_of_view(feet + Vec3::Y * OVER_HEAD, (eye, camera)))
            .flatten();
        ui.vm.partners.push(PartnerView {
            player: seat.0,
            color: tokens.player(game, usize::from(seat.0)),
            arrow,
            over,
            metres: me.map_or(0, |me| me.distance(stands).round() as u32),
        });
    }
}
