//! Conversations of players who share one screen (splitscreen,
//! `dialogue::OneScreen`), on the proving ground with the host, a guest
//! driving the companion and a guest driving the second companion. They
//! cover:
//! - a guest's own conversation filling the screen: it holds every player,
//!   its guest alone answers, skips and leaves, and nobody's reply is marked;
//! - the host's player taking it over before a story reply is offered, its
//!   character brought beside the guest's when far off, and left where it is
//!   when near, and the scripts going on with the skills of the guest's
//!   character;
//! - a computer's screen in its user's own part, or filling the screen;
//! - one conversation at a time on the screen;
//! - a guest who dropped leaving the conversation to the host's player;
//! - the setting kept through a save;
//! - a player alone talking as before.

use super::*;
use crate::script::dialogue::OneScreen;

/// Where the host's character stands far from the talk (metres from the
/// entry), farther than those who take part are left.
const HOST_FAR: [f32; 2] = [11.9, 2.0];
/// How near the host's character comes to the guest's at most (metres).
const BESIDE_M: f32 = 3.0;

/// A run of every seat with a body, on one screen that `fills` says what
/// fills.
fn on_one_screen(fills: OneScreen) -> Result<Run, String> {
    let mut run = Run::new(SEATS, Some(Seat(1)))?;
    run.follow(&[(BUDDY2, Some(Seat(2)))], Some(Seat(0)))?;
    run.silent.clear();
    run.world.set_show_replies(true);
    run.world.set_one_screen(fills);
    run.step(&[]);
    Ok(run)
}

/// The listener, whether it is the party's, and the marks of `id`.
fn state(run: &Run, id: u32) -> Option<(u32, bool, usize)> {
    run.conversation(id)
        .map(|c| (c.listener.0, c.party, c.marks.len()))
}

/// The cases of players who share one screen (see the module's docs).
pub(super) fn one_screen() -> Result<Vec<Case>, String> {
    Ok(vec![
        ("one_screen_chooser", chooser()?),
        ("one_screen_takeover", takeover()?),
        ("one_screen_terminal", terminal()?),
        ("one_screen_one_at_a_time", one_at_a_time()?),
        ("one_screen_dropped", dropped()?),
        ("one_screen_saved", saved()?),
        ("one_screen_alone", alone()?),
    ])
}

fn chooser() -> Result<Result<String, String>, String> {
    let mut run = on_one_screen(OneScreen::Terminals)?;
    let guest = run.body(1)?;
    // "Again." and "Goodbye." only, no story reply.
    let id = run.start(1, TALKER, "probe_chat")?;
    let seen = (0..SEATS).all(|seat| {
        run.last
            .talk_for(Seat(seat))
            .is_some_and(|talk| talk.id == id)
    });
    let begun = state(&run, id);
    run.replies_up();
    run.answers(&[(0, Pick::Reply(GOODBYE)), (2, Pick::Reply(GOODBYE))]);
    run.answers(&[(0, Pick::Point(AGAIN)), (0, Pick::Leave)]);
    let others = state(&run, id);
    let may = [0, 1, 2].map(|seat| {
        run.conversation(id)
            .and_then(|talk| run.last.may_leave(Seat(seat), &talk))
            .is_some()
    });
    run.answers(&[(1, Pick::Reply(GOODBYE))]);
    let ended = state(&run, id).is_none();
    let own = Some((guest.0, true, 0));
    Ok(check(
        seen && begun == own && others == own && may == [false, true, false] && ended,
        format!(
            "every screen shows it {seen}; begun {begun:?}, after the others' answers {others:?}, \
             who may leave {may:?}; its guest's Goodbye ended it {ended}"
        ),
    ))
}

fn takeover() -> Result<Result<String, String>, String> {
    let mut found = Vec::new();
    for from in [HOST_FAR, HOST_ASIDE] {
        let mut run = on_one_screen(OneScreen::Terminals)?;
        let (host, guest) = (run.body(0)?, run.body(1)?);
        let skills = ranks(&mut run, host, guest)?;
        run.put(guest, TALK_FROM);
        run.put(host, from);
        let id = run.start(1, TALKER, "probe_talk")?;
        let listened = state(&run, id).map(|(listener, ..)| listener);
        let apart_before = between(&run, host, guest);
        let guest_at = origin(&run, guest);
        run.replies_up();
        run.step(&[]);
        let taken = state(&run, id);
        let asking = run.conversation(id).map(|c| c.asking != ObjectId::INVALID);
        let apart_after = between(&run, host, guest);
        let moved = match (guest_at, origin(&run, guest)) {
            (Some(a), Some(b)) => apart(a, b),
            _ => f32::MAX,
        };
        // "Again." runs the line's script once more, for the host's player
        // now. It still goes by the skills of the guest's character.
        run.forget_tokens();
        run.answers(&[(0, Pick::Reply(AGAIN))]);
        let read = run.last.talk.tokens.get(&SPEAKER_SKILL_TOKEN).cloned();
        let own_skill = read.is_some() && skills[0] != skills[1] && read == skills[1];
        run.replies_up();
        // The guest's pick does nothing now, and the host's runs.
        run.answers(&[(1, Pick::Reply(GOODBYE))]);
        let guest_out = state(&run, id).is_some();
        run.answers(&[(0, Pick::Reply(GOODBYE))]);
        let host_ends = state(&run, id).is_none();
        let near = match from == HOST_FAR {
            true => apart_before > BESIDE_M && apart_after < BESIDE_M,
            false => (apart_before - apart_after).abs() < 0.1,
        };
        let ok = listened == Some(guest.0)
            && taken == Some((host.0, true, 0))
            && asking == Some(false)
            && moved < 0.1
            && guest_out
            && host_ends
            && near
            && own_skill;
        found.push((
            ok,
            format!(
                "the host's character {apart_before:.1} m off, then {apart_after:.1} m; taken \
                 over {taken:?}, a request {asking:?}, the guest moved {moved:.2} m, its pick \
                 refused {guest_out}, the host's ended it {host_ends}; skills \
                 {skills:?}, its script read {read:?}"
            ),
        ));
    }
    let told: Vec<String> = found.iter().map(|(_, told)| told.clone()).collect();
    Ok(check(found.iter().all(|(ok, _)| *ok), told.join("; ")))
}

fn terminal() -> Result<Result<String, String>, String> {
    let mut found = Vec::new();
    for fills in [OneScreen::Conversations, OneScreen::Terminals] {
        let mut run = on_one_screen(fills)?;
        let guest = run.body(1)?;
        let id = run.start(1, TALKER, "probe_screen")?;
        let host_sees = run.last.talk_for(Seat(0)).is_some();
        let begun = state(&run, id);
        run.replies_up();
        run.answers(&[(1, Pick::Reply(GOODBYE))]);
        let full = fills == OneScreen::Terminals;
        found.push((
            host_sees == full && begun == Some((guest.0, full, 0)) && state(&run, id).is_none(),
            format!("{fills:?}: the host sees it {host_sees}, begun {begun:?}"),
        ));
    }
    let told: Vec<String> = found.iter().map(|(_, told)| told.clone()).collect();
    Ok(check(found.iter().all(|(ok, _)| *ok), told.join("; ")))
}

fn one_at_a_time() -> Result<Result<String, String>, String> {
    let mut run = on_one_screen(OneScreen::Terminals)?;
    let id = run.start(1, TALKER, "probe_chat")?;
    let second = run.start(0, MERCHANT, "probe_chat");
    let up: Vec<u32> = run.last.talk.conversations.iter().map(|c| c.id).collect();
    Ok(check(
        up == [id],
        format!("the first {id}, the second {second:?}, under way {up:?}"),
    ))
}

fn dropped() -> Result<Result<String, String>, String> {
    let mut run = on_one_screen(OneScreen::Terminals)?;
    let host = run.body(0)?;
    let id = run.start(1, TALKER, "probe_chat")?;
    run.drop_seat(1);
    let after = state(&run, id);
    run.replies_up();
    run.answers(&[(0, Pick::Reply(GOODBYE))]);
    let ended = state(&run, id).is_none();
    Ok(check(
        after == Some((host.0, true, 0)) && ended,
        format!("after its guest dropped {after:?}, ended by the host {ended}"),
    ))
}

fn saved() -> Result<Result<String, String>, String> {
    let run = on_one_screen(OneScreen::Conversations)?;
    let again = run.reloaded()?.world.script_state().talk.one_screen;
    Ok(check(
        again == OneScreen::Conversations,
        format!("loaded again {again:?}"),
    ))
}

fn alone() -> Result<Result<String, String>, String> {
    let mut run = Run::new(1, None)?;
    run.world.set_one_screen(OneScreen::Terminals);
    let id = run.start(0, TALKER, "probe_talk")?;
    let begun = state(&run, id);
    Ok(check(
        begun.is_some_and(|(_, party, _)| !party),
        format!("begun {begun:?}"),
    ))
}
