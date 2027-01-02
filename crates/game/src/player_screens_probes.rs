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
