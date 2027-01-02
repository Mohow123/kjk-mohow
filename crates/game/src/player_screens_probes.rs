//! The probes of `player_screens`: what is one player's own stays theirs.

use super::*;
use sim::probe::check;

/// How often a player's system ran, and what it heard.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
struct Tally {
    seat: u8,
    runs: u32,
    heard: Vec<u32>,
}

/// What both players' systems read: one world.
#[derive(Resource, Default)]
struct Shared(u32);

#[derive(Message, Clone, Copy)]
struct Said(u32);

/// Whether the first player's `Tally` counted as changed, frame by frame.
#[derive(Resource, Default)]
struct Noticed(Vec<bool>);

fn count(
    mut tally: ResMut<Tally>,
    mut shared: ResMut<Shared>,
    mut said: MessageReader<Said>,
    seat: Res<OwnSeat>,
    mut runs: Local<u32>,
) {
    *runs += 1;
    shared.0 += 1;
    tally.seat = seat.0.0;
    tally.runs = *runs;
    tally.heard.extend(said.read().map(|said| said.0));
}

pub fn probes() -> sim::probe::Checks {
    vec![
        ("split_screens_apart", apart()),
        ("split_screens_one_player", one_player()),
        ("split_screens_own_camera", own_camera()),
        ("split_partner_arrow", partner_arrow()),
    ]
}

fn game(further: usize) -> App {
    let mut app = App::new();
    let seats = (1..=further).map(|at| Some(sim::Seat(at as u8)));
    app.init_resource::<Tally>()
        .init_resource::<Shared>()
        .init_resource::<Noticed>()
        .init_resource::<Seats>()
        .add_message::<Said>()
        .insert_resource(OwnSeat(sim::Seat(0)))
        .insert_resource(FurtherSeats(seats.collect()))
        .own_resource::<Tally>(fresh)
        .own_resource::<OwnSeat>(|_| OwnSeat(sim::Seat(0)))
        .further_systems(Phase::Screens, |schedule| {
            schedule.add_systems(count);
        })
        .add_systems(
            Update,
            (
                |world: &mut World| run(world, Phase::Screens),
                |tally: Res<Tally>, mut noticed: ResMut<Noticed>| {
                    noticed.0.push(tally.is_changed());
                },
            )
                .chain(),
        );
    app
}

/// The systems of three players each have their own locals, seat and
/// resource, and each hears every message once. What is shared is one for
/// all. The first player's own are the same afterwards, and not marked
/// changed.
fn apart() -> Result<String, String> {
    let mut app = game(2);
    for said in 0..3 {
        app.world_mut().write_message(Said(said));
        app.update();
    }
    let first = app.world().resource::<Tally>().clone();
    let shared = app.world().resource::<Shared>().0;
    let noticed = app.world().resource::<Noticed>().0.clone();
    let seat = app.world().resource::<OwnSeat>().0;
    let others: Vec<Option<Tally>> = (1..=2)
        .map(|at| kept(app.world_mut(), at, |own| own.resource::<Tally>().clone()))
        .collect();
    let wanted = |seat| Tally {
        seat,
        runs: 3,
        heard: vec![0, 1, 2],
    };
    check(
        first == Tally::default()
            && seat == sim::Seat(0)
            && shared == 6
            && noticed == [true, false, false]
            && others == [Some(wanted(1)), Some(wanted(2))]
            && !app.world().contains_resource::<Running>(),
        format!(
            "the first has {first:?}, changed {noticed:?}; the others {others:?}; shared {shared}"
        ),
    )
}

/// With one player here nothing runs again, and a player who leaves takes
/// what they had along.
fn one_player() -> Result<String, String> {
    let mut app = game(0);
    app.update();
    let alone = app.world().resource::<Shared>().0;
    let set = |app: &mut App, seats: Vec<Option<sim::Seat>>| {
        app.insert_resource(FurtherSeats(seats));
        app.update();
        app.update();
    };
    set(&mut app, vec![Some(sim::Seat(1))]);
    let played = kept(app.world_mut(), 1, |own| own.resource::<Tally>().runs);
    set(&mut app, vec![None]);
    let gone = kept(app.world_mut(), 1, |_| ()).is_none();
    set(&mut app, vec![Some(sim::Seat(1))]);
    let anew = kept(app.world_mut(), 1, |own| own.resource::<Tally>().runs);
    check(
        alone == 0 && played == Some(2) && gone && anew == Some(2),
        format!("alone {alone}, then {played:?} runs, gone {gone}, again {anew:?}"),
    )
}

/// The same system finds the first player's camera in the scene, and each
/// further player's in the copy that draws their view. A player without a
/// view has none.
fn own_camera() -> Result<String, String> {
    #[derive(Resource, Default)]
    struct Found(Vec<Option<f32>>);
    fn look(camera: OwnCamera, mut found: ResMut<Found>) {
        found
            .0
            .push(camera.get().map(|(place, _)| place.translation().x));
    }
    let mut app = game(2);
    app.init_resource::<Found>()
        .further_systems(Phase::View, |schedule| {
            schedule.add_systems(look);
        })
        .add_systems(
            PostUpdate,
            (look, |world: &mut World| run(world, Phase::View)).chain(),
        );
    let at = |x: f32| GlobalTransform::from_translation(Vec3::X * x);
    app.world_mut()
        .spawn((Camera3d::default(), Camera::default(), at(1.0)));
    app.world_mut()
        .spawn((SplitView(1), Camera::default(), at(2.0)));
    app.update();
    let found = &app.world().resource::<Found>().0;
    check(
        *found == [Some(1.0), Some(2.0), None],
        format!("the three players look from {found:?}"),
    )
}

/// Each player's view shows where the other player is. The first looks at the
/// second, and has the second's number over their head. The second looks away
/// from the first, and has an arrow to them. Neither shows before a player
/// turns the setting on, and it is on only for the player who did.
fn partner_arrow() -> Result<String, String> {
    use crate::cast::BodyRoots;
    use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
    let config = sim::WorldConfig {
        seats: 2,
        ..sim::WorldConfig::one_seat()
    };
    let snapshot = sim::SimWorld::new(config, sim::Level::arena())
        .map_err(|error| format!("the arena: {error:?}"))?
        .snapshot();
    let bodies: Vec<sim::SimId> = (0..2)
        .filter_map(|seat| Some(snapshot.body(sim::Seat(seat))?.id))
        .collect();
    let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
    let mut app = App::new();
    let first = Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        false,
    );
    app.add_plugins((PlayerScreensPlugin, crate::partner_view::PartnerViewPlugin))
        .init_resource::<Seats>()
        .insert_resource(first)
        .insert_resource(OwnSeat(sim::Seat(0)))
        .insert_resource(FurtherSeats(vec![Some(sim::Seat(1))]))
        .insert_resource(crate::sim_host::PresentedSnapshot(presented, Vec::new()));
    // The first stands at the origin and the second 10 metres ahead. Both
    // look that way, which is down -z.
    let places = [Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0)];
    let mut roots = BodyRoots::default();
    for (at, (id, place)) in bodies.into_iter().zip(places).enumerate() {
        let feet = app
            .world_mut()
            .spawn(GlobalTransform::from_translation(place));
        roots.0.insert(id, feet.id());
        let camera = Camera {
            computed: ComputedCameraValues {
                clip_from_view: glam::camera::rh::proj::directx::perspective_infinite_reverse(
                    1.0, 2.0, 0.1,
                ),
                target_info: Some(RenderTargetInfo {
                    physical_size: UVec2::new(800, 400),
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        };
        let eye = GlobalTransform::from_translation(place + Vec3::Y * 1.7);
        match at {
            0 => app.world_mut().spawn((Camera3d::default(), camera, eye)),
            _ => app.world_mut().spawn((SplitView(at as u32), camera, eye)),
        };
    }
    app.insert_resource(roots);
    // Of each player: whom they see, and whether by an arrow or a number.
    let shown = |app: &mut App| {
        let of = |own: &mut World| {
            let partners = own.resource::<Ui>().vm.partners.iter();
            partners
                .map(|other| (other.player, other.arrow.is_some(), other.over.is_some()))
                .collect::<Vec<_>>()
        };
        let world = app.world_mut();
        [of(world), kept(world, 1, of).unwrap_or_default()]
    };
    let on = |own: &mut World| {
        let key = ui::draw::PARTNER_ARROW.to_string();
        let settings = &mut own.resource_mut::<Ui>().vm.settings;
        settings.insert(key, "true".into());
    };
    app.update();
    let unset = shown(&mut app);
    on(app.world_mut());
    app.update();
    let first = shown(&mut app);
    kept(app.world_mut(), 1, on);
    app.update();
    let both = shown(&mut app);
    let over = vec![(1, false, true)];
    check(
        unset == [Vec::new(), Vec::new()]
            && first == [over.clone(), Vec::new()]
            && both == [over, vec![(0, true, false)]],
        format!(
            "whom each player sees, by an arrow and by a number: {unset:?} while unset, {first:?} with it on for the first, {both:?} with it on for both"
        ),
    )
}
