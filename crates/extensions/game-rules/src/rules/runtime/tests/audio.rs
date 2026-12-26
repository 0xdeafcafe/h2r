//! `sound_to*` on the host (`super::super::world::audio`): the VM's call
//! becomes a held sound until the authority answer is in, and a host with
//! no lookup of a sound tag refuses the script by the sound's path. And
//! `announce`: the game event the boundary posts.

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
    audio::set_resolver(Some(Box::new(|path: &str| (path == STINGER).then_some(0xe123_0045))));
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
