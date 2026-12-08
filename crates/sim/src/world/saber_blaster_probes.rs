//! The probes of a lightsaber in the right hand and a blaster in the left
//! (`kjk sim probes --only "lightsaber and blaster"`), the pair a session
//! option allows (`Snapshot::saber_and_blaster`), on the proving ground, no
//! install:
//! - with the option on, holding the off-hand fire button
//!   (`holds::OFF_HAND`) fires the left hand's blaster from the left
//!   muzzle, at the blaster's own rate, while the torso keeps the
//!   lightsaber's stance; with the option off it fires nothing;
//! - [Attack] fires no bolt: it swings the lightsaber;
//! - the blaster rolls with KOTOR's off-hand penalty
//!   (`passive::hand_attack`);
//! - [Feat attack] fires the blaster's feat attack (a Power Blast here);
//! - the blaster's bolts and the lightsaber's swings both hurt a hostile
//!   in front of the player;
//! - a hostile creature holding the pair never fires its blaster;
//! - a bolt deflected by a character holding the pair costs
//!   `duel.bolts.one_hand` percent of the Stamina it would cost with a
//!   lightsaber alone, and only when the option is on.

use super::{Fighting, SimWorld};
use crate::combat::Sheet;
use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
use crate::combat::sheet::feats;
use crate::combat::{Fighter, Sheath, mind};
use crate::input::{Command, Seat, TickInput, buttons, holds};
use crate::math;
use crate::module::{ObjectData, ObjectKind, Placement, Repute};
use crate::probe::{Checks, check};
use crate::snapshot::{SimId, Snapshot};
use crate::{StepReason, WorldConfig};

const MSEC: u32 = 8;
/// The hostile's tag.
const FOE: &str = "probe_saber_blaster_foe";

pub fn probes() -> Checks {
    vec![
        ("fires_beside_saber", fires_beside_saber()),
        ("off_without_option", off_without_option()),
        ("attack_swings", attack_swings()),
        ("off_hand_penalty", off_hand_penalty()),
        ("feat_attack", feat_attack()),
        ("shot_hits", shot_hits()),
        ("swing_hits", swing_hits()),
        ("creature_never_fires", creature_never_fires()),
        ("one_hand_deflection", one_hand_deflection()),
    ]
}

/// The dev Jedi: a lightsaber in the right hand and a blaster pistol in
/// the left.
fn pair() -> Sheet {
    let sheet = Sheet::dev_jedi();
    debug_assert!(sheet.saber_and_blaster());
    sheet
}

/// A bolt the player fired: when (sim ms), its side of the eye (+ right),
/// its weapon's base item and to hit, and whether it was a Power Blast.
#[derive(Debug, Clone, Copy)]
struct Fired {
    ms: u64,
    side: f32,
    base_item: u16,
    attack: i8,
    power: bool,
}

struct Range {
    world: SimWorld,
    tick: u64,
    fired: Vec<Fired>,
    /// Whether the torso's animation changed on a step a bolt left.
    torso_moved: bool,
    /// The hostile, if one stands in front of the player.
    foe: Option<SimId>,
    /// The hostile's HP before the first step and after the last.
    foe_hp: (i32, i32),
    last: Option<Snapshot>,
    /// The yaw (degrees) of the last command sent.
    sent_yaw: f32,
    /// Whether the view stays level (pitch 0) while it turns to the
    /// hostile, as a swing at a standing body wants.
    level: bool,
}

impl Range {
    /// The player as `sheet`, the option `on` or off, and a hostile `foe`
    /// metres in front of it, if given.
    fn new(sheet: Sheet, on: bool, foe: Option<(f32, Sheet)>) -> Result<Range, String> {
        Range::on(crate::determinism::proving_ground(), sheet, on, foe)
    }

    /// `Range::new` with the duels' made-up skeleton and animations, which
    /// a lightsaber needs to meet a body: the proving ground has none.
    fn posed(sheet: Sheet, on: bool, foe: Option<(f32, Sheet)>) -> Result<Range, String> {
        let ground = crate::determinism::proving_ground();
        let anims = crate::trace::duel_anims(&crate::trace::Missing::None)?;
        let module = (**ground.module().ok_or("the ground has no module")?).clone();
        let posed = crate::Level::new(
            ground.name(),
            ground.collision().clone(),
            std::sync::Arc::new(anims),
        )
        .with_module(module);
        Range::on(posed, sheet, on, foe)
    }

    fn on(
        ground: crate::Level,
        sheet: Sheet,
        on: bool,
        foe: Option<(f32, Sheet)>,
    ) -> Result<Range, String> {
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        let entry = data.entry.position;
        if let Some((metres, foe)) = foe {
            // Down the room from its entry, where it is longest.
            let yaw = (crate::determinism::TURN_DEGREES + 90.0).to_radians();
            let (sin, cos) = collision::trig::sin_cos(yaw);
            let at = [entry[0] + metres * cos, entry[1] + metres * sin, entry[2]];
            data.placements.push(Placement::Own(ObjectData {
                kind: ObjectKind::Creature,
                tag: FOE.into(),
                sheet: Some(Sheet {
                    faction: HOSTILE_1,
                    max_hp: 2000,
                    ..foe
                }),
                ..ObjectData::unknown(FOE, at, 0.0)
            }));
            data.repute = Repute::at_war([PLAYER, HOSTILE_1]);
        }
        let config = WorldConfig {
            sheet: Sheet {
                max_hp: 5000,
                ..sheet
            },
            ..WorldConfig::one_seat()
        };
        let mut world =
            SimWorld::new(config, ground.with_module(data)).map_err(|error| error.to_string())?;
        world.set_saber_and_blaster(on);
        let start = world.snapshot();
        let objects = crate::Instances::in_snapshot(world.level(), &start);
        let foe = start
            .entities
            .iter()
            .find(|e| objects.of_entity(e).is_some_and(|data| data.tag == FOE))
            .map(|e| e.id);
        let hp = foe
            .and_then(|id| start.get(id))
            .and_then(|e| e.fighter)
            .map_or(0, |f| f.hp);
        let mut range = Range {
            world,
            tick: 0,
            fired: Vec::new(),
            torso_moved: false,
            foe,
            foe_hp: (hp, hp),
            last: None,
            sent_yaw: crate::determinism::TURN_DEGREES + 90.0,
            level: false,
        };
        range.poke(|fighter| fighter.sheath = Sheath::Drawn);
        Ok(range)
    }

    /// Changes the player's fighter between steps.
    fn poke(&mut self, change: impl Fn(&mut Fighter)) {
        let mut query = self.world.world.query::<(&super::Id, &mut Fighting)>();
        let me = self.world.snapshot().own(Seat(0)).map(|me| me.id);
        for (id, mut fighting) in query.iter_mut(&mut self.world.world) {
            if Some(id.0) == me {
                change(&mut fighting.0);
            }
        }
    }

    /// The view that looks at the hostile from the player's eye, else down
    /// the room. The view the player ends with is the command's turned by
    /// the spawn's turn (`delta`), so the command takes that turn off.
    fn angles(&self) -> [i16; 3] {
        let aimed = self.last.as_ref().and_then(|snapshot| {
            let me = snapshot.own(Seat(0))?.player?;
            let foe = snapshot.get(self.foe?)?.player?;
            let chest = math::add(foe.origin, [0.0, 0.0, 16.0]);
            let (pitch, yaw) = mind::aim(mind::eye(&me), chest);
            let pitch = if self.level { 0.0 } else { pitch };
            let delta = mind::turn(me.view[1], self.sent_yaw);
            Some((pitch, yaw - delta))
        });
        let (pitch, yaw) = aimed.unwrap_or((2.0, crate::determinism::TURN_DEGREES + 90.0));
        crate::moves::view_angles(pitch, yaw)
    }

    /// `ms` of steps with `buttons` pressed and `held` held, aimed at the
    /// hostile if there is one.
    fn run(&mut self, ms: u32, buttons: u16, held: u8) {
        for _ in 0..ms / MSEC {
            self.tick += 1;
            let angles = self.angles();
            self.sent_yaw = math::short_to_degrees(angles[1]);
            let command = Command {
                angles,
                buttons,
                holds: held,
                ..Command::default()
            };
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            let snapshot = crate::step(
                &mut self.world,
                self.tick,
                &input,
                MSEC,
                StepReason::Authority,
            );
            let Some(me) = snapshot.own(Seat(0)) else {
                continue;
            };
            let Some(ps) = me.player else { continue };
            let (_, right, _) = math::angle_vectors(ps.view);
            let eye = mind::eye(&ps);
            let torso = |part: crate::motion::Part| (part.anim, part.flip);
            let moved = self
                .last
                .as_ref()
                .and_then(|last| last.own(Seat(0)))
                .and_then(|was| was.player)
                .is_some_and(|was| torso(was.torso) != torso(ps.torso));
            for missile in snapshot.entities.iter().filter_map(|e| e.missile) {
                if missile.owner == me.id && missile.from_ms == snapshot.time_ms {
                    self.torso_moved |= moved;
                    self.fired.push(Fired {
                        ms: snapshot.time_ms,
                        side: math::dot(math::sub(missile.base, eye), right),
                        base_item: missile.weapon.base_item,
                        attack: missile.weapon.attack_bonus,
                        power: missile.power,
                    });
                }
            }
            if let Some(hp) = self
                .foe
                .and_then(|id| snapshot.get(id))
                .and_then(|e| e.fighter)
                .map(|f| f.hp)
            {
                self.foe_hp.1 = hp;
            }
            self.last = Some(snapshot);
        }
    }

    /// The gaps (ms) between the bolts fired.
    fn gaps(&self) -> Vec<u64> {
        self.fired.windows(2).map(|w| w[1].ms - w[0].ms).collect()
    }
}

/// The left hand's blaster's base item in `pair()`.
fn left_base() -> u16 {
    pair().weapons[1].map_or(0, |weapon| weapon.base_item)
}

/// With the option on, the off-hand fire button held for a second fires
/// the left hand's blaster, every bolt from the left of the eye, at the
/// pistol's own refire, while the torso keeps the lightsaber's stance.
fn fires_beside_saber() -> Result<String, String> {
    let mut range = Range::new(pair(), true, None)?;
    range.run(1000, 0, holds::OFF_HAND);
    let refire =
        u64::from(crate::combat::weapons::primary(crate::combat::sheet::Blaster::Pistol).refire_ms);
    let gaps = range.gaps();
    let left = range.fired.iter().all(|bolt| bolt.side < 0.0);
    let gun = range.fired.iter().all(|bolt| bolt.base_item == left_base());
    let paced = gaps.iter().all(|gap| *gap + u64::from(MSEC) >= refire);
    check(
        range.fired.len() >= 2 && left && gun && paced && !range.torso_moved,
        format!(
            "{} bolts, all left {left}, all the left gun's {gun}, gaps {gaps:?} (refire \
             {refire}), torso moved {}",
            range.fired.len(),
            range.torso_moved
        ),
    )
}

/// With the option off, the same button fires nothing: the pair is KOTOR's
/// refusal again, and the lightsaber alone fights.
fn off_without_option() -> Result<String, String> {
    let mut range = Range::new(pair(), false, None)?;
    range.run(1000, 0, holds::OFF_HAND);
    check(
        range.fired.is_empty(),
        format!("{} bolts", range.fired.len()),
    )
}

/// [Attack] held swings the lightsaber and fires no bolt.
fn attack_swings() -> Result<String, String> {
    let mut range = Range::new(pair(), true, None)?;
    range.run(1000, buttons::ATTACK, 0);
    check(
        range.fired.is_empty(),
        format!("{} bolts", range.fired.len()),
    )
}

/// Each bolt rolls with the left hand's to hit: the off-hand penalty of the
/// two-weapon tables (`passive::hand_attack(sheet, 1)`), the same as
/// `damage::in_hand(sheet, 1)` gives the pistol.
fn off_hand_penalty() -> Result<String, String> {
    let sheet = pair();
    let mut range = Range::new(sheet, true, None)?;
    range.run(600, 0, holds::OFF_HAND);
    let wanted = crate::combat::damage::in_hand(&sheet, 1).attack_bonus;
    let penalty = crate::combat::passive::hand_attack(&sheet, 1);
    let attacks: Vec<i8> = range.fired.iter().map(|bolt| bolt.attack).collect();
    check(
        !attacks.is_empty() && attacks.iter().all(|a| *a == wanted) && penalty < 0,
        format!("to hit {attacks:?}, wanted {wanted} (off-hand penalty {penalty})"),
    )
}

/// With Power Blast known, [Feat attack] held 1.1 s and let go fires one
/// Power Blast from the left hand's blaster.
fn feat_attack() -> Result<String, String> {
    let mut sheet = pair();
    sheet.feats = sheet.feats.with(feats::POWER_BLAST[0]);
    let mut range = Range::new(sheet, true, None)?;
    range.run(1100, 0, holds::FEAT | holds::OFF_HAND);
    range.run(200, 0, 0);
    check(
        matches!(&range.fired[..], [blast] if blast.power && blast.side < 0.0),
        format!("{:?}", range.fired),
    )
}

/// A hostile 4 m ahead loses HP to the left hand's blaster.
fn shot_hits() -> Result<String, String> {
    let mut range = Range::new(pair(), true, Some((4.0, Sheet::commoner())))?;
    range.run(8, 0, 0);
    range.run(2000, 0, holds::OFF_HAND);
    let (before, after) = range.foe_hp;
    check(
        range.foe.is_some() && !range.fired.is_empty() && after < before,
        format!(
            "{} bolts; hostile HP {before} then {after}",
            range.fired.len()
        ),
    )
}

/// A hostile 1 m ahead loses HP to the lightsaber's swings, with no bolt
/// fired. [Attack] is held 10 s, long enough for several swings. The
/// ground carries the duels' made-up skeleton, so the blade has a pose.
fn swing_hits() -> Result<String, String> {
    let mut range = Range::posed(pair(), true, Some((1.0, Sheet::commoner())))?;
    range.level = true;
    range.run(8, 0, 0);
    range.run(10000, buttons::ATTACK, 0);
    let (before, after) = range.foe_hp;
    check(
        range.foe.is_some() && range.fired.is_empty() && after < before,
        format!(
            "{} bolts; hostile HP {before} then {after}",
            range.fired.len()
        ),
    )
}

/// A hostile creature holding a lightsaber and a blaster, 5 m from the
/// player, fires no bolt from its blaster over 4 s, with the option on. Its
/// thrown lightsaber is a missile too, and is not counted.
fn creature_never_fires() -> Result<String, String> {
    let mut range = Range::new(Sheet::dev_soldier(), true, Some((5.0, pair())))?;
    let mut bolts = std::collections::BTreeSet::new();
    for _ in 0..4000 / MSEC {
        range.run(MSEC, 0, 0);
        let Some(snapshot) = range.last.as_ref() else {
            continue;
        };
        for entity in &snapshot.entities {
            if entity.missile.is_some_and(|missile| {
                Some(missile.owner) == range.foe && missile.weapon.base_item == left_base()
            }) {
                bolts.insert(entity.id);
            }
        }
    }
    check(
        range.foe.is_some() && bolts.is_empty(),
        format!("{} bolts from the hostile", bolts.len()),
    )
}

/// A creature holding the pair, in the air (where a deflection costs
/// enough for the extra share to show), deflects a bolt from ahead. With
/// the option on it pays `duel.bolts.one_hand` percent of what it pays with
/// the option off, before the Jedi Defense tier's saving and rounding
/// (`shots::cost`, `shots::bolt_price`).
fn one_hand_deflection() -> Result<String, String> {
    use crate::combat::saber::duel::shots;
    let bolt = crate::combat::Missile {
        owner: SimId(99),
        weapon: Sheet::dev_soldier().weapons[0].ok_or("no pistol")?,
        cadence_ms: 0,
        share: 1000,
        base: [10.0, 0.0, 0.0],
        from_ms: 0,
        velocity: [-100.0, 0.0, 0.0],
        half_size: 2.0,
        blockable: true,
        until_ms: 2000,
        lob: None,
        held: None,
        scripted: false,
        power: false,
    };
    let mut ps = crate::motion::MotionState::standing([0.0; 3], 0.0);
    ps.ground = None;
    let sheet = pair();
    let spent = |on: bool| {
        let mut fighter = Fighter::of(&sheet);
        fighter.saber.on = true;
        fighter.saber.duel.points = 90;
        let mut rng = crate::rng::SimRng::new(7, 0);
        let fate = crate::world::sabers::duel::bolt_block(
            (false, on),
            &mut fighter,
            &ps,
            &sheet,
            &bolt,
            [10.0, 0.0, 0.0],
            false,
            (Some([100.0, 0.0, 0.0]), 0),
            (100, 1),
            &mut rng,
        );
        (fate.is_some(), 90 - i32::from(fighter.saber.duel.points))
    };
    let blocker = |one_hand: bool| shots::Blocker {
        airborne: true,
        one_hand,
        ..shots::Blocker::default()
    };
    let tier = crate::combat::saber::Kit::of(&sheet).jedi_defense;
    let deflect = super::firing::in_hand(&sheet, &Fighter::of(&sheet), 0).deflect;
    let price = |one_hand| shots::bolt_price(shots::cost(&blocker(one_hand), false), tier, deflect);
    let (plain, mixed) = (spent(false), spent(true));
    check(
        plain == (true, price(false)) && mixed == (true, price(true)) && mixed.1 > plain.1,
        format!(
            "option off: {plain:?} (wanted {}); option on: {mixed:?} (wanted {}); costs before \
             the tier {} and {}",
            price(false),
            price(true),
            shots::cost(&blocker(false), false),
            shots::cost(&blocker(true), false)
        ),
    )
}
