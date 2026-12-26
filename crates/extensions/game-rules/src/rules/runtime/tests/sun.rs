//! The time of day on the host: a script reads the variant's hour and sets
//! its own, this machine's sun and the clients are told when it changes, and
//! both have the match's own back when the script gives it up or goes.

use ::rules::sun::Sun;

use super::*;

const H: i32 = 1 << 16;

const SKY: &str = "rules \"Sky\" 1\ntype slayer\nrequires sky.time\n\
                   global var chosen: int = 0\nglobal var moving: bool = false\nglobal var kills: int = 0\n\
                   on init { chosen = variant.time_of_day\n moving = variant.day_night }\n\
                   on kill(victim, killer) { kills = kills + 1\n\
                   if kills == 1 { set_time_of_day(6.0, 1.0) } else { reset_time_of_day() } }\n";

#[test]
fn the_script_sets_the_sun_and_gives_it_back() {
    let ir = ::rules::compile(SKY).unwrap();
    assert_eq!(host_refusal(&ir), None);
    let store = Local::default();
    let blob = ir.encode();
    let s = shared(&store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    let lit = Ext { time_of_day: 19, day_night: true, ..Ext::in_effect(&block(prefix(&ir.id()), 0)) };
    let (mut m, _) = guest(lit.encode(), SLAYER);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    let r = |s: &Arc<Shared>, name: &str| s.lock().running().unwrap().vm.global(name).unwrap();
    assert_eq!((r(&s, "chosen"), r(&s, "moving")), (19, 1), "the variant's own");
    let mut tick = |n: u32, kill: bool| {
        m.put_u32(GAME_TIME + 8, TICK + n);
        let _ = s.lock().pre_tick(&m);
        s.lock().finish(TICK + n, Some(true), Vec::new());
        if kill {
            s.lock().kill(&m, 0, Some(1));
        }
        s.lock().post_tick(&m, &[]);
    };
    tick(1, false);
    assert!(!s.lock().sunned && s.lock().sun_cue.is_none(), "nothing set is nothing to say");
    tick(2, true);
    let clock = s.lock().running().unwrap().vm.sun().expect("set");
    assert_eq!((clock.hour, clock.speed), (6 * H, H));
    assert!(s.lock().sunned, "this machine's sun has it");
    assert_eq!(crate::match_sun::script(), Some(clock));
    assert_eq!(s.lock().sun_cue.unwrap().0, Some(clock), "the clients have it");
    tick(3, true);
    assert_eq!(crate::match_sun::script(), None);
    assert!(!s.lock().sunned);
    assert_eq!(s.lock().sun_cue.unwrap().0, None, "the clients were told");
    s.lock().ended();
    assert!(s.lock().sun_cue.is_none());
}

#[test]
fn the_authority_sends_the_clock_when_it_changes_and_repeats_it() {
    let repeat = ::rules::show::SUN_REPEAT;
    let (dusk, dawn) = (Sun::new(19 * H, 0, 0), Sun::new(6 * H, 0, 0));
    assert!(!sun_due(None, None, 5), "nothing sent and nothing to say");
    assert!(sun_due(None, dusk, 5));
    assert!(sun_due(Some((dusk, 5)), dawn, 6));
    assert!(!sun_due(Some((dusk, 5)), dusk, 5 + repeat - 1));
    assert!(sun_due(Some((dusk, 5)), dusk, 5 + repeat));
    // Given back: at once, and again for a client that missed it.
    assert!(sun_due(Some((dusk, 5)), None, 6));
    assert!(sun_due(Some((None, 6)), None, 6 + repeat));
}
