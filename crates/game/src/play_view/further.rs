//! The cameras of the further players on this machine (splitscreen).
//!
//! `View` draws one world, and has the characters every player here sees.
//! Its camera is the first player's. Each further player has the same
//! camera state of their own (`Eye`). For one step of a further player's
//! camera, `Eye::swap` puts that state in the view in place of the first
//! player's, the view's own code moves the camera (`View::third_person`),
//! and a second swap takes it out again. So every rule of the camera is the
//! same for each player, and the first player's camera moves as it does in
//! a game of one.
//!
//! Each player has first person or third person as their own settings say
//! (`camera.view`). In first person a further player's eye is planned and
//! placed by the same code as the first player's (`View::plan_further`,
//! `View::look_further`), and only their own camera leaves out the head of
//! their character (`first_person::camera_layers`).
//!
//! Their keys turn and zoom it, and their lock-on turns it, as the first
//! player's do (`own_keys`).

use super::*;

/// The further players here, from the second on: the seat each plays, none
/// while they have none (`sim_host`).
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct FurtherSeats(pub Vec<Option<sim::Seat>>);

/// Where each further player's camera stands this frame, in the order of
/// `FurtherSeats`.
#[derive(Resource, Debug, Default, Clone)]
pub struct FurtherShots(pub Vec<Option<FurtherShot>>);

/// A further player's camera for one frame.
#[derive(Debug, Clone, Copy)]
pub struct FurtherShot {
    /// In the game's space, metres.
    pub eye: [f32; 3],
    /// Pitch, yaw and roll, in degrees.
    pub angles: [f32; 3],
    /// From the bottom of the view to its top, in degrees.
    pub fov: f32,
    /// How far from the eye the view starts (metres).
    pub near: f32,
    /// The line of the crosshair, for the commands (`CameraAim`).
    pub aim: [i8; 3],
    /// The camera looks through the character's own eyes.
    pub first: bool,
    /// What the player aims at is picked along this line (`Aim`), none
    /// while they fly a droid or watch another character.
    pub look: Option<sim::target::Look>,
    /// What their character uses, which says whether the crosshair shows.
    pub hands: Hands,
    /// Their gun, for the crosshair's gap.
    pub gun: Option<crate::shots::ReticleInput>,
}

#[cfg(feature = "probes")]
impl FurtherShot {
    /// At the world's middle, looking ahead.
    pub fn still() -> FurtherShot {
        FurtherShot {
            eye: [0.0; 3],
            angles: [0.0; 3],
            fov: 60.0,
            near: 0.1,
            aim: [0; 3],
            first: false,
            look: None,
            hands: Hands::Away,
            gun: None,
        }
    }
}

/// What the view keeps for one player's camera: the fields of `View` of the
/// same names.
pub(super) struct Eye {
    /// The seat the camera follows, and the world it was started in.
    seat: Option<sim::Seat>,
    generation: u32,
    me: Option<SimId>,
    watched: Option<SimId>,
    /// This player's own camera options (`Settings::of_player`).
    tune: crate::camera_tune::CameraTune,
    camera: ThirdPerson,
    camera_mode: CameraMode,
    first: FirstPerson,
    /// Where the own eyes are this frame and how they look, while this
    /// player looks through them.
    through: Option<EyeShot>,
    /// How far the view through them reached last frame (`Cast::eye_view`).
    reach: [f32; 2],
    orbit: [f32; 2],
    locked: bool,
    lock_yaw: Option<f32>,
    lock_framing: f32,
    lock_point: Option<[f32; 3]>,
    lock_reach: f32,
    recentring: bool,
    loose: bool,
    free_heading: Option<f32>,
    looked: f32,
    free_orbit: Option<f32>,
    handed: Option<[f32; 2]>,
    hold: Option<([f32; 2], f32)>,
    owed: [f32; 2],
    seen_view: Option<([f32; 2], [f32; 2])>,
    swapped: bool,
    snap_camera: bool,
    holstered: bool,
    grenade_kept_ms: Option<f32>,
    hands: Hands,
    was_armed: bool,
    item_kept_ms: Option<f32>,
    own: OwnTimeline,
    following: bool,
    own_eyes: bool,
}

impl Eye {
    /// The camera of player `at` on this machine, 1 for the second.
    fn new(at: usize, seat: Option<sim::Seat>, generation: u32) -> Eye {
        Eye {
            seat,
            generation,
            me: None,
            watched: None,
            tune: crate::camera_tune::CameraTune::default(),
            camera: ThirdPerson::default(),
            camera_mode: CameraMode::Third,
            first: FirstPerson::of_player(at),
            through: None,
            reach: [1.0; 2],
            orbit: [0.0; 2],
            locked: false,
            lock_yaw: None,
            lock_framing: 0.0,
            lock_point: None,
            lock_reach: 1.0,
            recentring: false,
            loose: false,
            free_heading: None,
            looked: 0.0,
            free_orbit: None,
            handed: None,
            hold: None,
            owed: [0.0; 2],
            seen_view: None,
            swapped: false,
            snap_camera: false,
            holstered: true,
            grenade_kept_ms: None,
            hands: Hands::Away,
            was_armed: false,
            item_kept_ms: None,
            own: OwnTimeline::default(),
            following: false,
            own_eyes: false,
        }
    }

    /// How wide this player sees, in degrees up and down.
    fn fov(&self) -> f32 {
        let fov = framed_fov(&self.camera, &self.tune);
        match self.through {
            Some(_) => fov * self.first.widening(),
            None => fov,
        }
    }

    /// This state and the view's change places.
    fn swap(&mut self, view: &mut View) {
        macro_rules! swap {
            ($($field:ident),+ $(,)?) => {
                $(std::mem::swap(&mut self.$field, &mut view.$field);)+
            };
        }
        if let Some(seat) = &mut self.seat {
            std::mem::swap(seat, &mut view.cast.seat);
        }
        swap!(
            me,
            watched,
            tune,
            camera,
            camera_mode,
            first,
            orbit,
            locked,
            lock_yaw,
            lock_framing,
            lock_point,
            lock_reach,
            recentring,
            loose,
            free_heading,
            looked,
            free_orbit,
            handed,
            hold,
            owed,
            seen_view,
            swapped,
            snap_camera,
            holstered,
            grenade_kept_ms,
            hands,
            was_armed,
            item_kept_ms,
            own,
            following,
            own_eyes,
        );
    }
}

/// What a further player aims with this frame, for the systems that find
/// their target and draw their crosshair (`player_screens::Phase::View`).
fn own_aim(
    (running, shots): (
        Res<crate::player_screens::Running>,
        Option<Res<FurtherShots>>,
    ),
    (presented, seat): (Res<PresentedSnapshot>, Res<OwnSeat>),
    (mut aim, mut eyes): (ResMut<Aim>, ResMut<first_person::Eyes>),
    fire: Option<ResMut<crate::shots::OwnFire>>,
) {
    let shot = shots.and_then(|shots| shots.0.get(running.0 - 1).copied().flatten());
    *aim = Aim(
        shot.and_then(|shot| shot.look),
        shot.map_or(Hands::Away, |shot| shot.hands),
    );
    eyes.0 = shot
        .filter(|shot| shot.first)
        .and_then(|_| cast::me(presented.0.current(), seat.0));
    if let Some(mut fire) = fire {
        fire.reticle_input = shot.and_then(|shot| shot.gun);
        fire.reticle = None;
    }
}

/// A further player's keys, orbit and lock move their camera, as `view_keys`
/// has the first player's move the view's own.
fn own_keys(
    mut keys: ViewKeys,
    (running, look_turn): (
        Res<crate::player_screens::Running>,
        Option<Res<crate::target_view::LookTurn>>,
    ),
    view: Option<ResMut<View>>,
) {
    let Some(mut view) = view else {
        return;
    };
    let view = &mut *view;
    let mut further = std::mem::take(&mut view.further);
    if let Some(eye) = further.get_mut(running.0 - 1) {
        eye.swap(view);
        keys.take(view, running.0);
        view.snap_camera = look_turn.is_some_and(|turn| turn.0.is_some() || turn.1 > 0.0);
        eye.swap(view);
    }
    view.further = further;
}

/// What a further player's systems read of their camera is their own.
pub(super) fn register(app: &mut App) {
    use crate::player_screens::{OwnResources, Phase, fresh};
    app.own_resource::<Aim>(fresh)
        .own_resource::<CameraTaken>(fresh)
        .own_resource::<first_person::Eyes>(fresh)
        .own_resource::<crate::shots::OwnFire>(fresh)
        .own_resource::<crate::camera_tune::Orbit>(fresh)
        .own_resource::<crate::camera_tune::CameraTune>(|world| {
            crate::player_screens::own_settings(world).camera()
        })
        .further_systems(Phase::Input, |schedule| {
            schedule.add_systems((
                crate::camera_tune::steer
                    .in_set(crate::camera_tune::Steered)
                    .after(crate::hud_api::Picked)
                    .after(crate::hud_api::BarUsed),
                own_keys.after(crate::split_input::OwnRead),
            ));
        })
        .further_systems(Phase::View, |schedule| {
            schedule.add_systems(own_aim.in_set(Drawn));
        });
}

impl View {
    /// A camera for each of `seats`, started over in a new world and for a
    /// player who changed seats, and whom each follows in `newest`.
    ///
    /// Each has the camera options of that player, where the first player's
    /// stand (`View::tuned`). `settings` are none while they did not change.
    pub(super) fn seat_further(
        &mut self,
        seats: &FurtherSeats,
        settings: Option<&crate::settings::Settings>,
        newest: &Snapshot,
    ) {
        let generation = self.generation;
        self.further.truncate(seats.0.len());
        for (at, &seat) in seats.0.iter().enumerate() {
            if self.further.len() == at {
                self.further.push(Eye::new(at + 1, seat, generation));
            }
            let eye = &mut self.further[at];
            if (eye.seat, eye.generation) != (seat, generation) {
                let (tune, camera_mode) = (eye.tune, eye.camera_mode);
                // What it hid is still known, and is shown again.
                let mut first = std::mem::take(&mut eye.first);
                first.restart();
                *eye = Eye {
                    tune,
                    camera_mode,
                    first,
                    ..Eye::new(at + 1, seat, generation)
                };
            }
            if let Some(settings) = settings.filter(|_| self.tuned) {
                let own = settings.of_player(at + 1);
                eye.tune = own.camera();
                eye.camera_mode = if own.first_person() {
                    CameraMode::First
                } else {
                    CameraMode::Third
                };
            }
            eye.me = seat.and_then(|seat| cast::me(newest, seat));
            let standing = seat
                .and_then(|seat| newest.standing(seat))
                .map(|entity| entity.id);
            // A player whose body is down watches the party, as the first
            // player does. One with no seat has no view.
            eye.watched = seat.and_then(|_| camera_subject(newest, standing, 0));
        }
    }

    /// One step of each further player's camera to `ms`, `frame_ms` after
    /// the last.
    pub(super) fn advance_further(&mut self, ms: f64, frame_ms: f32) {
        let mut further = std::mem::take(&mut self.further);
        for eye in &mut further {
            eye.swap(self);
            self.third_person(ms, frame_ms);
            eye.swap(self);
        }
        self.further = further;
    }

    /// The eye of each further player who looks through their own, as planned
    /// for this frame before the bodies are posed (`first_person`). None of
    /// them does unless `may`. `dt` is the seconds since the last frame.
    pub(super) fn plan_further(
        &mut self,
        times: (f64, f64),
        (dt, may): (f32, bool),
        commands: &mut Commands,
    ) -> Vec<Option<first_person::Planning>> {
        self.cast.further_eyes.clear();
        self.cast.further = self.further.iter().map(|eye| eye.me).collect();
        let mut further = std::mem::take(&mut self.further);
        let plans = (further.iter_mut())
            .map(|eye| {
                let (seat, view) = (eye.seat, eye.reach);
                eye.swap(self);
                let through = may
                    && self.camera_mode == CameraMode::First
                    && self.me.is_some()
                    && self.watched == self.me
                    && seat.is_some_and(|seat| self.talk_of(seat).is_none());
                let planning = if through {
                    own_planning(self, times, None, dt)
                } else {
                    self.first.show(commands);
                    None
                };
                let planned = (planning.as_ref()).and_then(|planning| plan_eye(self, planning));
                if let (Some(me), Some(planned)) = (self.me, planned) {
                    let through = cast::Through {
                        eye: planned,
                        view,
                        turn: [0.0; 2],
                    };
                    self.cast.further_eyes.insert(me, through);
                }
                eye.swap(self);
                planning
            })
            .collect();
        self.further = further;
        plans
    }

    /// Places the eye of each further player who looks through their own,
    /// once the bodies are posed at `ms`, and says whose eyes those are.
    /// `aspect` is how many times as wide as it is high a player's view is.
    pub(super) fn look_further(
        &mut self,
        plans: &[Option<first_person::Planning>],
        drawn: &first_person::Drawn,
        (ms, aspect): (f64, f32),
        commands: &mut Commands,
    ) -> Vec<SimId> {
        let mut through = Vec::new();
        let mut further = std::mem::take(&mut self.further);
        for (eye, planning) in further.iter_mut().zip(plans) {
            eye.swap(self);
            let shot = planning.as_ref().and_then(|planning| {
                let at = self.subject(ms, None)?;
                let angles = looked_around(at.view, self.orbit);
                Some((posed_eye(self, planning, drawn, &at, commands)?, angles))
            });
            if shot.is_none() {
                self.first.show(commands);
            }
            self.own_eyes = shot.is_some();
            self.following = shot.is_none()
                && self.me.is_some()
                && self.watched == self.me
                && self.camera_mode == CameraMode::Third
                && self.history.last().is_some_and(|newest| {
                    let talks = eye.seat.is_some_and(|seat| self.talk_of(seat).is_some());
                    newest.minigame.is_none() && !talks
                });
            if !self.following {
                self.clear_owed();
            }
            through.extend(self.me.filter(|_| shot.is_some()));
            eye.swap(self);
            eye.through = shot;
            eye.reach = reach_of(eye.fov(), aspect);
        }
        self.further = further;
        through
    }

    /// The view that the camera of further player `at` (0 is the second) was
    /// built from this frame (`View::drawn_view`).
    pub(super) fn further_view(&self, at: usize) -> Option<[f32; 3]> {
        let eye = self.further.get(at)?;
        cast::blended(&self.history, eye.watched?, self.render_ms).map(|at| at.view)
    }

    /// Where the further players' cameras stand (the game's space, metres),
    /// for the characters near them to be posed too.
    pub(super) fn further_eyes(&self) -> Vec<Vec3> {
        (self.further.iter())
            .filter(|eye| eye.camera.started)
            .map(|eye| Vec3::from_array(eye.camera.shown) * UNIT)
            .collect()
    }

    /// The conversation that a further player's screen shows.
    pub(super) fn talk_of(&self, seat: sim::Seat) -> Option<&sim::script::dialogue::Conversation> {
        self.history.last()?.talk_for(seat)
    }

    /// Each further player's camera at `ms`, none for one with nobody to
    /// follow. `film` is where the camera of a seat's conversation stands, as
    /// that of a computer's camera picture does.
    pub(super) fn further_shots(
        &self,
        ms: f64,
        film: &dyn Fn(sim::Seat) -> Option<TalkShot>,
    ) -> FurtherShots {
        let shots = (1..).zip(&self.further).map(|(player, eye)| {
            // The droid they fly, else the body they watch (`subject`).
            let droid = (eye.seat).and_then(|seat| cast::remote_in(&self.history, seat, ms));
            let flies = droid.is_some();
            let at = match droid {
                Some(droid) => cast::remote_body(&droid),
                None => cast::blended(&self.history, eye.watched?, ms)?,
            };
            if !eye.camera.started && eye.through.is_none() {
                return None;
            }
            let soles = cast::soles(at.origin);
            let filmed = eye.seat.and_then(film);
            // Free of the character or locked on, the camera aims along its
            // own line, as the first player's does (`place_camera`).
            let orbit = match eye.loose || eye.locked {
                true => [0.0; 2],
                false => eye.orbit,
            };
            let ((eye_at, angles, fov), look) = camera_shot(
                (&eye.camera, orbit, CameraMode::Third),
                (None, filmed, eye.through),
                (soles, eye.fov()),
            );
            let look = look.filter(|_| !flies && filmed.is_none() && eye.watched == eye.me);
            let aim = look.map_or([0; 3], |look| {
                let player = sim::motion::MotionState {
                    origin: at.origin,
                    view: at.view,
                    ..at.state
                };
                sim::combat::mind::aim_for(&player, look.from.map(|metres| metres / UNIT))
            });
            Some(FurtherShot {
                eye: eye_at,
                angles,
                fov,
                near: match eye.through.filter(|_| filmed.is_none()) {
                    Some(_) => eye.first.near(),
                    None => crate::scene::view_clip().near,
                },
                aim,
                first: eye.through.is_some() && filmed.is_none(),
                look,
                hands: eye.hands,
                gun: (look.and(eye.me)).and_then(|me| {
                    self.own_gun(me, crate::split_views::split_fov(player, eye.fov()))
                }),
            })
        });
        FurtherShots(shots.collect())
    }
}
