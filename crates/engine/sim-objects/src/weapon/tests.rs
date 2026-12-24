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
    steps: Option<std::sync::Arc<crate::weapon_steps::WeaponSteps>>,
    model: crate::movement::MovementModel,
    format: Option<sim_tags::formats::TagFormat>,
    link_marker: u8,
    ai_held: bool,
}

impl WeaponHost for Fake {
    fn ai_fire_held(&mut self, _: &ObjectRecord, _: u32) -> bool {
        self.ai_held
    }
    fn constants(&self) -> Constants {
        Constants { tick: 0.5, heat_scale: 2.0, heat_weight: 4.0, spin_max: 10.0, spin_min: -10.0 }
    }
    fn definition(&self, _: Datum) -> Definition {
        self.def.clone()
    }
    fn read16(&self, _: u32) -> u16 {
        0
    }
    fn weapon_steps(&self) -> std::sync::Arc<crate::weapon_steps::WeaponSteps> {
        self.steps.clone().unwrap_or_default()
    }
    fn movement_model(&mut self) -> crate::movement::MovementModel {
        self.model
    }
    fn format_of(&self, _: u32) -> sim_tags::formats::TagFormat {
        self.format.unwrap_or(sim_tags::formats::TagFormat::Halo2)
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
    async fn animate(&mut self, _: &mut ObjectRecord, _: u32, block: u32) {
        self.calls.push(format!("animate {block:#x}"));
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
    async fn value_started(&mut self, _: &mut ObjectRecord, start: u32, _: u32) {
        self.calls.push(format!("value started {start:#x}"));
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
    async fn effect_new(&mut self, _: &mut ObjectRecord, _: u32, _: u32) -> u32 {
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
    async fn weapon_trigger_begin_safe_tracking(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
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
        f.set(triggers::OUT_FLAG, self.link_marker);
        self.test_ok
    }
    async fn inputs(&mut self, _: &mut ObjectRecord, f: &mut Frame, _: u32, _: u32) {
        self.calls.push("inputs".into());
        f.set(triggers::OUT_FIRST, 1);
    }
    async fn weapon_trigger_fully_charged(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102d60 {t}"));
    }
    async fn weapon_trigger_release_charge(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102e10 {t}"));
    }
    async fn weapon_trigger_overcharged(&mut self, _: &mut ObjectRecord, _: u32, t: u32) {
        self.calls.push(format!("102f10 {t}"));
    }
    async fn weapon_barrel_check_for_reload(&mut self, _: &mut ObjectRecord, _: u32, barrel: u32) -> u8 {
        self.calls.push(format!("1023d0 {barrel}"));
        u8::from(self.start_ok)
    }
    async fn weapon_barrel_can_fire_this_tick(&mut self, _: &mut ObjectRecord, f: &mut Frame, _: u32, b: u32) -> bool {
        self.calls.push(format!("102100 {b}"));
        f.set(0x14, 0);
        f.set(0x17, 0);
        self.can_fire
    }
    async fn weapon_barrel_fire(&mut self, _: &mut ObjectRecord, _: u32, b: u32) {
        self.calls.push(format!("102fb0 {b}"));
    }
    async fn weapon_barrel_finish_recover(&mut self, _: &mut ObjectRecord, _: u32, b: u32) {
        self.calls.push(format!("103f60 {b}"));
    }
    async fn weapon_barrel_idle(&mut self, _: &mut ObjectRecord, _: u32, b: u32) {
        self.calls.push(format!("103dd0 {b}"));
    }
    async fn weapon_barrel_recover(&mut self, _: &mut ObjectRecord, _: u32, b: u32) {
        self.calls.push(format!("103e60 {b}"));
    }
    async fn overheat_effect(&mut self, _: &mut ObjectRecord, owner: u32, args: [u32; 3]) {
        self.calls.push(format!("overheat effect {owner:#x} {args:?}"));
    }
    async fn heat_byte(&mut self, _: &mut ObjectRecord, w: f32, s: f32) -> u8 {
        self.calls.push(format!("heat byte {w} {s}"));
        0x42
    }
    async fn step_effect_at(&mut self, _: &mut ObjectRecord, effect: u32, position: [f32; 3], forward: [f32; 3]) {
        self.calls.push(format!("effect at {effect:#x} {position:?} {forward:?}"));
    }
    async fn step_area_damage(&mut self, _: &mut ObjectRecord, a: crate::melee_hook::PendingArea) {
        self.calls.push(format!("area {:#x} {:?} {:#x}", a.damage, a.position, a.except));
    }
}

fn weapon() -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x300);
    r.put16(ANIMATION, 0xffff);
    r.put32(LINK, NONE);
    r.put32(EFFECT, NONE);
    r.put8(STATE_FLAGS, 0x20);
    r
}

fn def() -> Definition {
    Definition { effect: NONE, value_up_start: NONE, value_down_start: NONE, ..Default::default() }
}

fn run(host: &mut Fake, body: &mut ObjectRecord) -> u32 {
    block_on(update(host, body, OBJECT))
}

#[test]
fn a_queued_clang_effect_plays_first_and_once() {
    crate::melee_hook::queue_effect(crate::melee_hook::PendingEffect {
        effect: 0x33,
        position: [1.0, 2.0, 3.0],
        forward: [0.0, 1.0, 0.0],
    });
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    run(&mut host, &mut body);
    assert_eq!(host.calls[0], "effect at 0x33 [1.0, 2.0, 3.0] [0.0, 1.0, 0.0]");
    let mut again = Fake { def: def(), ..Default::default() };
    run(&mut again, &mut body);
    assert!(!again.calls.iter().any(|c| c.starts_with("effect at")), "{:?}", again.calls);
}

#[test]
fn a_queued_area_blow_lands_once_after_the_effects() {
    crate::melee_hook::queue_area(crate::melee_hook::PendingArea {
        damage: 0x44,
        owner: [1, 2, 3],
        except: 0x55,
        position: [1.0, 2.0, 3.0],
        direction: [0.0, 1.0, 0.0],
    });
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    run(&mut host, &mut body);
    assert_eq!(host.calls[0], "area 0x44 [1.0, 2.0, 3.0] 0x55");
    let mut again = Fake { def: def(), ..Default::default() };
    run(&mut again, &mut body);
    assert!(!again.calls.iter().any(|c| c.starts_with("area ")), "{:?}", again.calls);
}

#[test]
fn a_quiet_weapon_calls_the_first_three_and_goes_on() {
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    assert_eq!(run(&mut host, &mut body), 0);
    assert_eq!(host.calls, ["first", "charge 0xffffffff", "owner", "ready"]);
}

#[test]
fn the_blend_is_one_or_zero_when_the_definition_asks() {
    // A firing barrel's value rises by `(1 - blend) × up + blend × up_blend`
    // × the tick.
    let barrel = barrels::Barrel { value_up: 0.2, value_up_blend: 0.8, ..Default::default() };
    let def = |flags_12c| Definition { flags_12c, barrel_count: 1, barrels: vec![barrel], ..def() };
    let fired = || {
        let mut body = weapon();
        body.put8(0x1a4 + 1, 1);
        body
    };
    // `first` answers 1: the blend is 1.0.
    let mut host = Fake { def: def(1 << 27), ..Default::default() };
    let mut body = fired();
    run(&mut host, &mut body);
    assert_eq!(body.bf(0x1a4 + 0x1c), 0.4);
    // The charge, 0.25, otherwise.
    let mut host = Fake { def: def(0), ..Default::default() };
    let mut body = fired();
    run(&mut host, &mut body);
    assert_eq!(body.bf(0x1a4 + 0x1c), (0.75f32 * 0.2 + 0.8 * 0.25) * 0.5);
}

#[test]
fn the_owner_gives_the_holder_and_a_dead_link_is_cleared() {
    let mut host = Fake { def: def(), owner: 0x8001_0003, holder: 0x77, ..Default::default() };
    let mut body = weapon();
    body.put32(LINK, 0x1234);
    run(&mut host, &mut body);
    assert_eq!(body.b32(LINK), NONE, "badc0 answered none");
    assert!(host.calls.contains(&"lookup 0x1234".to_string()));
    // The holder is what a trigger in idle arm 5 asks the owner with.
    let t = triggers::Trigger { idle: 5, first: 0xffff, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), owner: 0x8001_0003, holder: 0x77, start_ok: true, test_ok: true, ..Default::default() };
    let mut body = weapon();
    body.put8(0x210, 0x81);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..3], ["start 0", "owner test 0x44 0x1b", "owner set 0"]);
}

#[test]
fn the_countdown_sets_its_bit_at_zero_and_the_result() {
    let mut host = Fake { def: def(), ..Default::default() };
    let mut body = weapon();
    body.put8(STATE_FLAGS, 0);
    body.put16(COUNTDOWN, 1);
    assert_eq!(run(&mut host, &mut body) & 0xff, 1);
    assert_eq!(body.b16(COUNTDOWN), 0);
    assert_eq!(body.b8(STATE_FLAGS) & 0x20, 0x20);
}

#[test]
fn the_value_moves_toward_its_target_and_clamps() {
    let mut host = Fake { def: Definition { value_rise: 4.0, value_fall: 1.0, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.putf(VALUE, 0.0);
    body.putf(VALUE_GOAL, 1.0);
    run(&mut host, &mut body);
    assert_eq!(body.bf(VALUE), 1.0, "0 + 4 × 0.5 is past the target");
    assert_eq!(body.b8(STATE_FLAGS) & 0x10, 0x10);
    assert!(!host.calls.iter().any(|c| c.starts_with("value started")), "no start is named");

    let mut host = Fake { def: Definition { value_rise: 4.0, value_fall: 1.0, value_down_start: 3, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.putf(VALUE, 1.0);
    body.putf(VALUE_GOAL, 0.0);
    run(&mut host, &mut body);
    assert_eq!(body.bf(VALUE), 0.5);
    // `1039a0` reads the start in `eax` (`1039a3 mov ebx, eax`): the
    // falling value hands it definition `+250`, the rising one `+248`.
    assert!(host.calls.contains(&"value started 0x3".to_string()), "{:?}", host.calls);

    let mut host = Fake { def: Definition { value_rise: 1.0, value_up_start: 5, value_down_start: 3, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.putf(VALUE, 0.0);
    body.putf(VALUE_GOAL, 1.0);
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"value started 0x5".to_string()), "{:?}", host.calls);
}

#[test]
fn the_heat_over_the_limit_starts_the_overheat_and_cools() {
    let mut host = Fake { def: Definition { heat_limit: 1.0, heat_floor: 0.0, cool: 1.0, ..def() }, ticks: 5, ..Default::default() };
    let mut body = weapon();
    body.putf(HEAT, 2.0);
    run(&mut host, &mut body);
    assert_eq!(body.b8(STATE_FLAGS) & 2, 2);
    assert_eq!(body.bf(HEAT), 1.5, "2 − 0.5 × 1");
    assert_eq!(host.calls[4..7], ["overheat owner", "overheat 0xe", "overheat ticks"]);
    assert!(host.calls.contains(&"overheat 0xf".to_string()), "(1.5 − 0) / 0.5 is 3, within 5 ticks: it ends");
}

#[test]
fn the_effect_follows_the_overheat_bit() {
    let mut host = Fake { def: Definition { effect: 1, ..def() }, ..Default::default() };
    let mut body = weapon();
    body.put8(STATE_FLAGS, 0x22);
    run(&mut host, &mut body);
    assert_eq!(body.b32(EFFECT), 0x55);
    let mut host = Fake { def: Definition { effect: 1, ..def() }, ..Default::default() };
    body.put8(STATE_FLAGS, 0x20);
    run(&mut host, &mut body);
    assert_eq!(host.calls.iter().filter(|c| c.starts_with("effect end")).count(), 1);
    assert_eq!(body.b32(EFFECT), NONE);
}

#[test]
fn the_entries_or_into_the_result_and_not_ready_is_set_while_rounds_remain() {
    let mut host = Fake { def: Definition { entries: 2, ..def() }, entry: 4, ..Default::default() };
    let mut body = weapon();
    body.put16(BUSY_TICKS, 3);
    assert_eq!(run(&mut host, &mut body) & 0xff, 5, "1 | 4");
    assert_eq!(body.b16(BUSY_TICKS), 2);
    assert_eq!(body.b8(INPUT_COUNT), 0);
    assert!(host.calls.contains(&"entry 1".to_string()));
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
    assert_eq!(&after_state(&host)[..1], ["start 1"]);
    assert_eq!(body.b32(0x210) & 0x20, 0x20);
    assert_eq!(body.b8(0x1a8 + 0x34) & 1, 1, "the barrel's state is marked");
}

#[test]
fn a_registered_automatic_release_cancels_only_the_buffered_repeat() {
    use sim_tags::formats::TagFormat;
    let mut steps = crate::weapon_steps::WeaponSteps::default();
    steps.cancel_repeat_on_release(crate::movement::MovementModel::Halo1);
    let t = triggers::Trigger { first: 0, second: 0xffff, ..Default::default() };
    for (format, burst, down, expected) in [
        (TagFormat::Halo1, 1, false, 0),
        (TagFormat::Halo1, 0, false, 1),
        (TagFormat::Halo1, 1, true, 1),
        (TagFormat::Halo2, 1, false, 1),
    ] {
        let mut host = Fake {
            def: with_trigger(t),
            steps: Some(std::sync::Arc::new(steps.clone())),
            start_ok: true,
            format: Some(format),
            ..Default::default()
        };
        let mut body = weapon();
        body.put8(0x210, if down { 0xa0 } else { 0x20 });
        body.put8(0x1a5, 1);
        body.put8(0x1a8, 9);
        body.put16(0x1aa, burst);
        run(&mut host, &mut body);
        assert_eq!(body.b8(0x1a8), 8 | expected, "{format:?}, burst {burst}, down {down}");
    }
}

#[test]
fn an_idle_trigger_with_nothing_down_stops_its_barrel() {
    let t = triggers::Trigger { first: 2, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    run(&mut host, &mut weapon());
    assert_eq!(&after_state(&host)[..1], ["stop 2"]);
    assert!(body_bits_cleared(&host));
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
    assert_eq!(run(&mut host, &mut body) & 0xff, 1, "a state byte is not zero: the result");
    assert_eq!(after_state(&host), Vec::<&str>::new());
}

fn with_barrel(b: barrels::Barrel) -> Definition {
    Definition { barrel_count: 1, barrels: vec![b], ..def() }
}

#[test]
fn a_barrel_returns_the_loops_index_over_the_result() {
    let mut host = Fake { def: with_barrel(Default::default()), ..Default::default() };
    assert_eq!(run(&mut host, &mut weapon()), 1 & !0xff, "index 1, nothing set");
    let mut host = Fake { def: Definition { barrel_count: -3, ..def() }, ..Default::default() };
    assert_eq!(run(&mut host, &mut weapon()), 0);
}

#[test]
fn an_idle_barrel_moves_to_firing_and_fires() {
    let mut host = Fake { def: with_barrel(Default::default()), can_fire: true, ..Default::default() };
    let mut body = weapon();
    body.put8(0x1a4 + 4, 1);
    run(&mut host, &mut body);
    assert_eq!(&after_state(&host)[..2], ["102100 0", "102fb0 0"]);
    assert_eq!(body.b8(0x1a4 + 1), 1);
    assert_eq!(body.b8(0x1a4 + 4) & 1, 0, "the start bit is spent");
}

#[test]
fn a_barrel_that_fires_a_shot_heats_spins_and_raises_its_value() {
    // `ff1b6..ff1b8`: `push edi; push ebx; mov byte [esp+1d], 1` sets
    // `[S+15]`, the fired byte, before `102fb0`. The tick of a shot heats
    // the barrel and raises its spin and value like any firing tick.
    let b = barrels::Barrel { heat_up: 0.5, heat_down: 0.5, spin_up: 2.0, spin_down: 2.0, value_up: 1.0, value_down: 1.0, ..Default::default() };
    let mut host = Fake { def: with_barrel(b), can_fire: true, ..Default::default() };
    let mut body = weapon();
    body.put8(0x1a4 + 1, 1);
    body.putf(0x1a4 + 0x10, 0.5);
    body.putf(0x1a4 + 0x1c, 0.25);
    body.putf(0x1a4 + 0x20, 1.0);
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"102fb0 0".to_string()), "{:?}", host.calls);
    assert_eq!(body.bf(0x1a4 + 0x10), 0.75, "the heat rises by heat_up × the tick");
    assert_eq!(body.bf(0x1a4 + 0x20), 2.0, "the spin rises by spin_up × the tick");
    assert!(body.bf(0x1a4 + 0x1c) > 0.25, "the value rises");
}

#[test]
fn an_unstarted_idle_barrel_checks_for_reload_with_its_own_index() {
    // Two barrels, neither started: each idle one calls `1023d0` with its
    // index in `eax` (`ff14c`), which the callee scales by `ec`.
    let mut host = Fake { def: Definition { barrel_count: 2, barrels: vec![Default::default(); 2], ..def() }, ..Default::default() };
    run(&mut host, &mut weapon());
    let asked: Vec<_> = host.calls.iter().filter(|c| c.starts_with("1023d0")).cloned().collect();
    assert_eq!(asked, ["1023d0 0", "1023d0 1"]);
}

#[test]
fn a_paired_barrel_waits_for_the_other() {
    let b = barrels::Barrel { flags: 1 << 9, ..Default::default() };
    let mut host = Fake { def: Definition { barrel_count: 2, barrels: vec![b, b], ..def() }, ..Default::default() };
    let mut body = weapon();
    body.put8(0x1a4 + 4, 1);
    body.put8(0x1a4 + 0x34 + 1, 1);
    run(&mut host, &mut body);
    assert_eq!(body.b8(0x1a4 + 1), 0, "the other fires: this one waits");
}

#[test]
fn a_firing_barrel_heats_and_starts_the_overheat_effect() {
    let b = barrels::Barrel { heat_up: 4.0, overheat: 0.5, ..Default::default() };
    let mut host = Fake { def: with_barrel(b), ..Default::default() };
    let mut body = weapon();
    body.put8(0x1a4 + 1, 1);
    body.put8(0x175, 3);
    run(&mut host, &mut body);
    assert_eq!(body.bf(0x1a4 + 0x10), 1.0, "capped");
    assert_eq!(body.b8(0x1a4 + 4) & 8, 8);
    assert!(host.calls.contains(&"overheat effect 0x80010002 [4294967295, 0, 4294967295]".to_string()));
    assert_eq!(body.b8(0x175), 0x42, "the host's x87 byte");
    assert!(host.calls.contains(&"heat byte 4 6".to_string()));
}

#[test]
fn the_spin_clamps_to_its_bounds() {
    assert_eq!(barrels::clamp(12.0, 10.0, true), 10.0);
    assert_eq!(barrels::clamp(5.0, 10.0, true), 5.0);
    assert_eq!(barrels::clamp(-12.0, -10.0, false), -10.0);
    assert_eq!(barrels::clamp(-5.0, -10.0, false), -5.0);
}

#[test]
fn the_animation_call_names_the_block_inside_the_body() {
    // `fe0cf`: `esi` is the body plus the word at `+12a`, not the object.
    let t = triggers::Trigger { first: 0xffff, second: 0xffff, ..Default::default() };
    let mut host = Fake { def: with_trigger(t), ..Default::default() };
    let mut body = weapon();
    body.put16(ANIMATION, 0x240);
    body.put16(0x240 + 6, 0xffff);
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"animate 0x240".to_string()), "{:?}", host.calls);
}

mod registered;

#[test]
fn an_ai_in_a_seat_that_disallows_ai_shooting_does_not_pull_the_trigger() {
    let t = triggers::Trigger { first: 1, second: 0xffff, ..Default::default() };
    // The body's input bits: trigger 0's down (bit 1) and held (bit 3).
    for (held_back, starts) in [(false, true), (true, false)] {
        let mut host = Fake { def: with_trigger(t), start_ok: true, ai_held: held_back, ..Default::default() };
        let mut body = weapon();
        body.put16(SHOT_FLAGS, 1 << 1 | 1 << 3);
        run(&mut host, &mut body);
        assert_eq!(host.calls.iter().any(|c| c == "start 1"), starts, "held back {held_back}: {:?}", host.calls);
    }
}
