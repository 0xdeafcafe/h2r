//! `sound_to*` on the host (`super::super::world::audio`): the VM's call
//! becomes a held sound until the authority answer is in, and a host with
//! no lookup of a sound tag refuses the script by the sound's path. And
//! `announce`: the game event the boundary posts. And `music`: the changes
//! the boundary makes and the cues it sends.

use super::*;
use crate::rules::world::audio;

const STINGER: &str = "sound/stinger";
const SRC: &str = "rules \"Stinger\" 1\ntype slayer\nrequires audio.play\n\
                   on kill(victim, killer) { sound_to_all(\"sound/stinger\") }\n";

#[test]
fn a_host_with_no_sound_lookup_names_the_sound_it_cannot_find() {
    let _g = audio::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    audio::set_resolver(None);
    let ir = ::rules::compile(SRC).unwrap();
    let why = audio::refusal(&ir).unwrap();
    assert!(why.contains(STINGER), "{why}");
}

#[test]
fn a_sound_is_held_until_the_authority_answers() {
    let _g = audio::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    audio::set_resolver(Some(Box::new(|_: ::rules::ir::TagGroup, path: &str| (path == STINGER).then_some(0xe123_0045))));
    let ir = ::rules::compile(SRC).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let store = Local::default();
    let blob = ir.encode();
    let s = shared(&store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let (m, _) = guest(block(prefix(&ir.id()), 0), SLAYER);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    s.lock().kill(&m, 0, Some(1));
    // The boundary makes the VM's queued call; with no authority answer yet
    // the sound waits and is neither a play nor a cue.
    let work = s.lock().pre_tick(&m).expect("the authority check");
    assert!(work.ask_authority);
    assert!(work.calls.is_empty());
    assert_eq!(
        s.lock().running().unwrap().pending(),
        [Call::SoundTo {
            to: ::rules::show::To::Everyone,
            path: STINGER.into(),
        }]
    );
}

/// The authority plays the music the VM's state holds: a change stops the
/// last and starts the next once, and a script that goes with its music on
/// leaves one boundary that stops it.
#[test]
fn the_music_changes_once_and_stops_with_the_script() {
    let _g = audio::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    audio::set_resolver(Some(Box::new(|_: ::rules::ir::TagGroup, _: &str| Some(0xe123_0045))));
    let src = "rules \"Loud\" 1\ntype slayer\nrequires audio.play\n\
               on init { music(\"sound/calm\") }\n\
               on kill(victim, killer) { music(\"sound/fight\") }\n";
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let store = Local::default();
    let blob = ir.encode();
    let s = shared(&store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let (mut m, _) = guest(block(prefix(&ir.id()), 0), SLAYER);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    let mut music = |n: u32| -> Vec<Call> {
        m.put_u32(GAME_TIME + 8, TICK + n);
        let work = s.lock().pre_tick(&m);
        let calls = work.map_or(Vec::new(), |w| w.calls);
        if n == 1 {
            s.lock().finish(TICK, Some(true), Vec::new());
        }
        if n == 3 {
            s.lock().kill(&m, 0, Some(1));
        }
        if n == 5 {
            s.lock().ended();
        }
        calls.into_iter().filter(|c| matches!(c, Call::Music { .. })).collect()
    };
    let change = |from: Option<&str>, to: Option<&str>| {
        vec![Call::Music { from: from.map(Into::into), to: to.map(Into::into) }]
    };
    assert_eq!(music(1), [], "no authority answer yet");
    assert_eq!(music(2), change(None, Some("sound/calm")));
    assert_eq!(music(3), []);
    assert_eq!(music(4), change(Some("sound/calm"), Some("sound/fight")));
    assert_eq!(music(5), []);
    assert_eq!(music(6), change(Some("sound/fight"), None));
    assert_eq!(music(7), []);
    audio::set_resolver(None);
}

#[test]
fn the_authority_sends_the_music_when_it_changes_and_repeats_it() {
    let repeat = ::rules::show::MUSIC_REPEAT;
    assert!(!music_due(None, None, 5), "nothing sent and nothing to say");
    assert!(music_due(None, Some(1), 5));
    assert!(music_due(Some((Some(1), 5)), Some(2), 6));
    assert!(!music_due(Some((Some(1), 5)), Some(1), 5 + repeat - 1));
    assert!(music_due(Some((Some(1), 5)), Some(1), 5 + repeat));
    // Silence goes at once, and again for a client that missed it.
    assert!(music_due(Some((Some(1), 5)), None, 6));
    assert!(!music_due(Some((None, 6)), None, 6 + repeat - 1));
    assert!(music_due(Some((None, 6)), None, 6 + repeat));
}

/// `announce` makes the game's own event of the type and index the name
/// says, with the player and their team as its cause, and posts it.
#[test]
fn an_announced_event_is_posted_with_the_player_as_its_cause() {
    const SP: u32 = 0x3400_0100;
    let src = "rules \"Streak\" 1\ntype slayer\nrequires audio.play\n\
               on kill(victim, killer) { if let k = killer { announce(\"flavor.killing_spree\", k) } }\n";
    let ir = ::rules::compile(src).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let store = Local::default();
    let blob = ir.encode();
    let s = shared(&store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let (mut m, datums) = guest(block(prefix(&ir.id()), 0), SLAYER);
    m.map(SP - 0x100, 0x100);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    s.lock().kill(&m, 0, Some(1));
    let work = s.lock().pre_tick(&m).expect("the announcement");
    let event = ::rules::voice::event("flavor.killing_spree").unwrap();
    assert_eq!(work.calls, [Call::Announce { event, player: 1 }]);

    let at = SP - 0x24;
    let mut posted = [0u32; 5];
    let runner = Arc::clone(&s);
    let entry = move |cx: Cx| -> EntryFuture {
        Box::pin(run_work(cx, Arc::clone(&runner), work.clone(), 0))
    };
    let run = testing::run(&entry, m, Regs { esp: SP, ..Regs::default() }, |c, m| {
        if c.target == points::GAME_EVENT_POST.base {
            for (k, word) in posted.iter_mut().enumerate() {
                *word = m.u32(at + 4 * k as u32).unwrap();
            }
        }
        Regs { eax: 1, ..Regs::default() }
    });
    assert_eq!(run.calls, [
        GuestCall::new(points::GAME_ENGINE_AUTHORITATIVE.base),
        GuestCall::new(points::GAME_EVENT_NEW.base).eax(at).ecx(1).edx(3).reserve(0x24),
        GuestCall::new(points::GAME_EVENT_POST.base).eax(at).reserve(0x24),
        GuestCall::new(points::GAME_TICK.base),
    ]);
    // The initializer is faked, so only the cause is written here.
    assert_eq!(posted[3..], [datums[1], 1]);
}

/// The events a script names are the ones the multiplayer globals' own
/// definitions list, block by block and in their order.
#[test]
fn the_announced_events_are_the_ones_the_tag_definitions_name() {
    let defs = tag_defs_data::FILES.iter().find(|(name, _)| *name == "mulg.txt").expect("mulg.txt").1;
    let mut listed = Vec::new();
    let mut block = "";
    for line in defs.lines().map(str::trim) {
        let mut words = line.split_whitespace().skip(1);
        match (words.next(), words.next()) {
            (Some("block"), Some(name)) if name.ends_with("_events") => block = name,
            (Some("enum16"), Some("event")) => {
                let values = line.rsplit_once("values=").unwrap().1;
                listed.push((block, values.split('|').collect::<Vec<_>>()));
            }
            _ => {}
        }
    }
    let ours: Vec<_> = ::rules::voice::EVENTS
        .iter()
        .map(|b| {
            let block = match b.name {
                "king" => "king_of_the_hill_events".to_string(),
                name => format!("{name}_events"),
            };
            (block, b.events.to_vec())
        })
        .collect();
    let listed: Vec<_> = listed.into_iter().map(|(b, v)| (b.to_string(), v)).collect();
    assert_eq!(ours, listed);
}
