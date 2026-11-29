use super::body::*;
use super::*;
use crate::lights::block_on;

const OBJECT: u32 = 0x8001_0002;

#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    def: Definition,
    owner: u32,
    holder: u32,
    ready: u8,
    lookup: u32,
    ticks: u32,
    entry: u8,
    start_ok: bool,
    can_fire: bool,
    test_ok: bool,
    test_word: u32,
}

impl WeaponHost for Fake {
    fn constants(&self) -> Constants {
        Constants { tick: 0.5 }
    }
    fn definition(&self, _: Datum) -> Definition {
        self.def.clone()
    }
    fn read16(&self, _: u32) -> u16 {
        0
    }
    fn holder_of(&self, _: u32) -> u32 {
        self.holder
    }
    async fn first(&mut self, _: &mut ObjectRecord, _: u32) -> u8 {
        self.calls.push("first".into());
        1
    }
    async fn charge(&mut self, _: &mut ObjectRecord, handle: u32, _: u32) -> f32 {
        self.calls.push(format!("charge {handle:#x}"));
        0.25
    }
    async fn owner(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("owner".into());
        self.owner
    }
    async fn lookup(&mut self, _: &mut ObjectRecord, handle: u32) -> u32 {
        self.calls.push(format!("lookup {handle:#x}"));
        self.lookup
    }
    async fn ready(&mut self, _: &mut ObjectRecord, _: u32) -> u8 {
        self.calls.push("ready".into());
        self.ready
    }
    async fn graph(&mut self, _: &mut ObjectRecord, _: u32, _: u32) -> u32 {
        self.calls.push("graph".into());
        0
    }
    async fn animate(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("animate".into());
    }
    async fn playing(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("playing".into());
    }
    async fn stopped(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("stopped".into());
    }
    async fn detached(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("detached".into());
    }
    async fn flagged(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("flagged".into());
    }
    async fn value_started(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("value started".into());
    }
    async fn overheat_owner(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("overheat owner".into());
        NONE
    }
    async fn overheat_notify(&mut self, _: &mut ObjectRecord, _: u32) {
        self.calls.push("overheat notify".into());
    }
    async fn overheat_state(&mut self, _: &mut ObjectRecord, _: u32, state: u32) {
        self.calls.push(format!("overheat {state:#x}"));
    }
    async fn overheat_ticks(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("overheat ticks".into());
        self.ticks
    }
    async fn effect_new(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("effect new".into());
        0x55
    }
    async fn effect_stop(&mut self, _: &mut ObjectRecord, e: u32) {
        self.calls.push(format!("effect stop {e:#x}"));
    }
    async fn effect_end(&mut self, _: &mut ObjectRecord, e: u32) {
        self.calls.push(format!("effect end {e:#x}"));
    }
    async fn entry(&mut self, _: &mut ObjectRecord, _: u32, index: u32) -> u8 {
        self.calls.push(format!("entry {index}"));
        self.entry
    }
    async fn start(&mut self, _: &mut ObjectRecord, _: u32, barrel: u32) -> bool {
        self.calls.push(format!("start {barrel}"));
        self.start_ok
    }
    async fn stop(&mut self, _: &mut ObjectRecord, _: u32, barrel: u16) {
        self.calls.push(format!("stop {barrel}"));
    }
    async fn can_fire(&mut self, _: &mut ObjectRecord, _: u32, t: u32) -> bool {
        self.calls.push(format!("can fire {t}"));
        self.can_fire
    }
    async fn fire(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("fire {t}"));
    }
    async fn owner_fire(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("owner fire {t}"));
    }
    async fn owner_spare(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("owner spare {t}"));
    }
    async fn owner_set(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("owner set {t}"));
    }
    async fn c103b70(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("103b70 {t}"));
    }
    async fn owner_test(&mut self, _: &mut ObjectRecord, f: &mut Frame, _: u32, word: usize, byte: usize) -> bool {
        self.calls.push(format!("owner test {word:#x} {byte:#x}"));
        f.set_word(word, self.test_word);
        f.set(byte, 9);
        self.test_ok
    }
    async fn owner_link(&mut self, _: &mut ObjectRecord, f: &mut Frame, _: u32) -> bool {
        self.calls.push("owner link".into());
        f.set_word(triggers::WORD_LINK, self.test_word);
        self.test_ok
    }
    async fn inputs(&mut self, _: &mut ObjectRecord, f: &mut Frame, _: u32) {
        self.calls.push("inputs".into());
        f.set(triggers::OUT_FIRST, 1);
    }
    async fn c102d60(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102d60 {t}"));
    }
    async fn c102e10(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102e10 {t}"));
    }
    async fn c102f10(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102f10 {t}"));
    }
    async fn rest(&mut self, _: &mut ObjectRecord, frame: &mut Frame, _: u32, holder: u32, blend: f32) -> u32 {
        self.calls.push(format!("rest {holder:#x} {blend} {}", frame.get(Frame::RESULT)));
        0
    }
}

fn weapon() -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x300);
    r.put16(ANIMATION, 0xffff);
    r.put32(LINK, NONE);
    r.put32(EFFECT, NONE);
    r.put8(FLAGS_16C, 0x20);
    r
}

fn def() -> Definition {
    Definition { effect: NONE, value_up_start: NONE, value_down_start: NONE, ..Default::default() }
}

fn run(host: &mut Fake, body: &mut ObjectRecord) -> u32 {
    block_on(update(host, body, OBJECT))
}

#[test]
fn a_quiet_weapon_calls_the_first_three_and_goes_on() {
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["first", "charge 0xffffffff", "owner", "ready", "rest 0xffffffff 0.25 0"]);
}

#[test]
fn the_blend_is_one_or_zero_when_the_definition_asks() {
    let mut host = Fake { def: Definition { flags_12c: 1 << 27, ..def() }, ..Default::default() };
    run(&mut host, &mut weapon());
    assert_eq!(host.calls.last().unwrap(), "rest 0xffffffff 1 0");
}

#[test]
fn the_owner_gives_the_holder_and_a_dead_link_is_cleared() {
    let mut host = Fake { def: def(), owner: 0x8001_0003, holder: 0x77, ..Default::default() };
    let mut body = weapon();
    body.put32(LINK, 0x1234);
    run(&mut host, &mut body);
    assert_eq!(body.b32(LINK), NONE, "badc0 answered none");
    assert!(host.calls.contains(&"lookup 0x1234".to_string()));
    assert_eq!(host.calls.last().unwrap(), "rest 0x77 0.25 0");
}

#[test]
fn the_countdown_sets_its_bit_at_zero_and_the_result() {
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    body.put8(FLAGS_16C, 0);
    body.put16(COUNTDOWN, 1);
    run(&mut host, &mut body);
    assert_eq!(body.b16(COUNTDOWN), 0);
    assert_eq!(body.b8(FLAGS_16C) & 0x20, 0x20);
    assert!(host.calls.last().unwrap().ends_with(" 1"));
}

#[test]
fn the_value_moves_toward_its_target_and_clamps() {
    let mut host = Fake { def: Definition { value_rise: 4.0, value_fall: 1.0, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.putf(VALUE, 0.0);
    body.putf(TARGET, 1.0);
    run(&mut host, &mut body);
    assert_eq!(body.bf(VALUE), 1.0, "0 + 4 × 0.5 is past the target");
    assert_eq!(body.b8(FLAGS_16C) & 0x10, 0x10);
    assert!(!host.calls.contains(&"value started".to_string()), "no start is named");

    let mut host = Fake { def: Definition { value_rise: 4.0, value_fall: 1.0, value_down_start: 3, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.putf(VALUE, 1.0);
    body.putf(TARGET, 0.0);
    run(&mut host, &mut body);
    assert_eq!(body.bf(VALUE), 0.5);
    assert!(host.calls.contains(&"value started".to_string()));
}

#[test]
fn the_heat_over_the_limit_starts_the_overheat_and_cools() {
    let mut host = Fake { def: Definition { heat_limit: 1.0, heat_floor: 0.0, cool: 1.0, ..def() }, ticks: 5, ..Default::default() };
    let mut body = weapon();
    body.putf(HEAT, 2.0);
    run(&mut host, &mut body);
    assert_eq!(body.b8(FLAGS_16C) & 2, 2);
    assert_eq!(body.bf(HEAT), 1.5, "2 − 0.5 × 1");
    assert_eq!(host.calls[4..7], ["overheat owner", "overheat 0xe", "overheat ticks"]);
    assert!(host.calls.contains(&"overheat 0xf".to_string()), "(1.5 − 0) / 0.5 is 3, within 5 ticks: it ends");
}

#[test]
fn the_effect_follows_the_overheat_bit() {
    let mut host = Fake { def: Definition { effect: 1, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.put8(FLAGS_16C, 0x22);
    run(&mut host, &mut body);
    assert_eq!(body.b32(EFFECT), 0x55);
    let mut host = Fake { def: Definition { effect: 1, ..def() }, ..Default::default() };
    body.put8(FLAGS_16C, 0x20);
    run(&mut host, &mut body);
    assert_eq!(host.calls.iter().filter(|c| c.starts_with("effect end")).count(), 1);
    assert_eq!(body.b32(EFFECT), NONE);
}

#[test]
fn the_entries_or_into_the_result_and_not_ready_is_set_while_rounds_remain() {
    let mut host = Fake { def: Definition { entries: 2, ..def() }, entry: 4, ..Default::default() };
    let mut body = weapon();
    body.put16(ROUNDS, 3);
    run(&mut host, &mut body);
    assert_eq!(body.b16(ROUNDS), 2);
    assert_eq!(body.b8(LOADED), 0);
    assert!(host.calls.contains(&"entry 1".to_string()));
    assert!(host.calls.last().unwrap().ends_with(" 5"), "1 | 4");
}

#[test]
fn comparisons_follow_comiss() {
    assert!(below(1.0, 2.0) && below(f32::NAN, 0.0) && !below(2.0, 2.0));
    assert!(below_or_equal(2.0, 2.0) && below_or_equal(f32::NAN, 0.0) && !below_or_equal(3.0, 2.0));
}

#[test]
fn the_frame_words_are_little_endian() {
    let mut f = Frame::default();
    f.set_word(0x3c, 0x0102_0304);
    assert_eq!((f.get(0x3c), f.get(0x3f), f.word(0x3c)), (4, 1, 0x0102_0304));
}

fn with_trigger(t: triggers::Trigger) -> Definition {
    Definition { trigger_count: 1, triggers: vec![t], ..def() }
}

fn after_state(host: &Fake) -> Vec<&str> {
    host.calls.iter().map(String::as_str).skip_while(|c| *c != "ready").skip(1).collect()
}

#[test]
fn an_idle_trigger_pressed_starts_its_barrel_and_marks_it() {
    let t = triggers::Trigger { first: 1, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), start_ok: true, ..Default::default() };
    let mut body = weapon();
    body.put8(0x20c, 0);
    body.put8(0x210, 0x80);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..2], ["start 1", "rest 0xffffffff 0.25 1"]);
    assert_eq!(body.b32(0x210) & 0x20, 0x20);
    assert_eq!(body.b8(0x1a8 + 0x34) & 1, 1, "the barrel's state is marked");
}

#[test]
fn an_idle_trigger_with_nothing_down_stops_its_barrel() {
    let t = triggers::Trigger { first: 2, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    run(&mut host, &mut weapon());
    assert_eq!(&after_state(&host)[..1], ["stop 2"]);
    assert_eq!(body_bits_cleared(&host), true);
}

fn body_bits_cleared(host: &Fake) -> bool {
    !host.calls.iter().any(|c| c.starts_with("start"))
}

#[test]
fn the_countdown_falls_and_an_empty_one_runs_state_one() {
    let t = triggers::Trigger { first: 0xffff, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    let mut body = weapon();
    body.put8(0x20c, 1);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..1], ["102d60 0"], "an empty countdown");
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    let mut body = weapon();
    body.put8(0x20c, 1);
    body.put16(0x20e, 3);
    body.put32(0x214, 0x66);
    run(&mut host, &mut body);
    assert_eq!(body.b16(0x20e), 0, "counted down to 2, then reset");
    assert_eq!(body.b8(0x20c), 0, "released, no input");
    assert!(host.calls.contains(&"effect end 0x66".to_string()));
    assert_eq!(body.b32(0x214), NONE);
}

#[test]
fn state_five_hands_the_owner_the_link() {
    let t = triggers::Trigger { first: 0xffff, second: 0xffff, input: 0, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), test_ok: true, test_word: 0x4242, ..Default::default() };
    let mut body = weapon();
    body.put8(0x20c, 5);
    body.put8(0x210, 0x80);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..2], ["owner test 0x3c 0x17", "owner set 0"]);
    assert_eq!((body.b32(LINK), body.b8(0x177)), (0x4242, 9));
}

#[test]
fn the_state_byte_past_seven_does_nothing() {
    let t = triggers::Trigger { first: 0xffff, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    let mut body = weapon();
    body.put8(0x20c, 8);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..1], ["rest 0xffffffff 0.25 1"], "a state byte is not zero: the result");
}
