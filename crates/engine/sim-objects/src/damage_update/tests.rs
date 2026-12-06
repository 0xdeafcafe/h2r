use super::*;
use crate::damage_steps::fake::{Fake as FakeStep, NoTags};
use crate::damage_steps::{Applied, DamageSteps, Phase};
use crate::lights::block_on;
use crate::movement::MovementModel;
use sim_tags::formats::TagFormat;

const OBJECT: u32 = 0xe200_0001;
const BODY: u32 = 0x7000_0000;
const INFO: u32 = 0x7100_0000;
const NONE: u32 = u32::MAX;

/// A host that answers from fields and logs its callouts.
struct Fake {
    kind: u8,
    info_ptr: u32,
    body: DamageBody,
    info: DamageInfo,
    actor: ActorRecord,
    sections: Vec<DamageSection>,
    definitions: Vec<SectionDefinition>,
    mode: u32,
    network: u8,
    black_eye: bool,
    holds: bool,
    check: bool,
    out: SectionOut,
    recent: u32,
    deplete: u32,
    /// The frame's leftover word at `+24`, as the entry finds it.
    frame: u32,
    log: Vec<String>,
    recents: Vec<Recent>,
    /// The match's model, the registered damage steps and the format of the
    /// object's definition, for the branch.
    model: MovementModel,
    steps: DamageSteps,
    format: TagFormat,
}

impl Fake {
    fn new() -> Self {
        let mut body = DamageBody::default();
        body.set_actor(NONE);
        body.set_player(NONE);
        // A weapon: not a unit.
        Fake {
            kind: 2,
            info_ptr: INFO,
            body,
            info: DamageInfo::default(),
            actor: ActorRecord::default(),
            sections: Vec::new(),
            definitions: Vec::new(),
            mode: 2,
            network: 0,
            black_eye: false,
            holds: false,
            check: true,
            out: SectionOut::default(),
            recent: 0,
            deplete: 0,
            frame: 0,
            log: Vec::new(),
            recents: Vec::new(),
            model: MovementModel::Halo2,
            steps: DamageSteps::default(),
            format: TagFormat::Halo2,
        }
    }

    fn flags(&self) -> u16 {
        self.body.flags()
    }
}

impl DamageHost for Fake {
    fn object(&self) -> u32 {
        OBJECT
    }
    fn body_address(&self) -> u32 {
        BODY
    }
    fn kind(&self) -> u8 {
        self.kind
    }
    fn body(&self) -> DamageBody {
        self.body.clone()
    }
    fn info_record(&self, _: u32) -> DamageInfo {
        self.info.clone()
    }
    fn actor_record(&self, _: u32) -> ActorRecord {
        self.actor.clone()
    }
    fn actor_slot(&self, datum: u32) -> u32 {
        datum
    }
    fn section(&self, index: i32) -> DamageSection {
        self.sections[index as usize].clone()
    }
    fn definition(&self, _: u32, index: u32) -> SectionDefinition {
        self.definitions[index as usize].clone()
    }
    fn game_mode(&self) -> u32 {
        self.mode
    }
    fn network_mode(&self) -> u8 {
        self.network
    }
    fn black_eye(&self) -> bool {
        self.black_eye
    }
    fn constants(&self) -> Constants {
        Constants {
            one: 1.0,
            threshold: 0.0,
            rate_scale: 10.0,
            max_overshield: 3.0,
            drain_scale: 2.0,
            byte_scale: 100.0,
        }
    }
    fn ticks(&self) -> i16 {
        2
    }
    fn dt(&self) -> f32 {
        0.5
    }
    fn frame_word(&self) -> u32 {
        self.frame
    }
    fn round(&self, v: f32) -> i32 {
        v.round_ties_even() as i32
    }
    fn set_stun(&mut self, v: u16) {
        self.body.set_stun(v);
    }
    fn set_regen_stun(&mut self, v: u16) {
        self.body.set_regen_stun(v);
    }
    fn set_flags(&mut self, v: u16) {
        self.body.set_flags(v);
    }
    fn set_shield(&mut self, v: f32) {
        self.body.set_shield(v);
    }
    fn set_vitality(&mut self, v: f32) {
        self.body.set_vitality(v);
    }
    fn set_shield_sum(&mut self, v: f32) {
        self.body.set_shield_sum(v);
    }
    fn set_shield_count(&mut self, v: u8) {
        self.body.set_shield_count(v);
    }
    fn set_section(&mut self, index: i32, section: &DamageSection) {
        self.sections[index as usize] = section.clone();
    }

    async fn damage_info(&mut self, _: u32) -> u32 {
        self.log.push("info".into());
        self.info_ptr
    }
    async fn section_check(&mut self, _: u32, _: u32, index: u32, kind: u32) -> bool {
        self.log.push(format!("check {index} {kind}"));
        self.check
    }
    async fn section_damage(&mut self, _: u32, _: u32, index: u32, kind: u32) -> SectionOut {
        self.log.push(format!("damage {index} {kind}"));
        self.out
    }
    async fn section_effects(&mut self, _: u32, out: &SectionOut) {
        self.log.push(format!("effects {:#x} {:#x}", out.effects, out.tail));
    }
    async fn section_destroyed(&mut self, _: u32) {
        self.log.push("destroyed".into());
    }
    async fn actor(&mut self, slot: u32) -> u32 {
        self.log.push(format!("actor {slot:#x}"));
        0x7200_0000
    }
    async fn owner(&mut self, _: u32, owner: Owner) {
        self.log.push(format!("owner {owner:?}"));
    }
    async fn deplete(&mut self, _: u32) -> u32 {
        self.log.push("deplete".into());
        self.deplete
    }
    async fn pending(&mut self, _: u32, a: u32, b: u32) {
        self.log.push(format!("pending {a:#x} {b:#x}"));
    }
    async fn player_rate(&mut self, player: u32, mode: u32) -> f32 {
        self.log.push(format!("player rate {player:#x} {mode}"));
        0.5
    }
    async fn overshield_owner(&mut self, _: u32) -> u32 {
        self.log.push("overshield owner".into());
        0x1234
    }
    async fn overshield_drain(&mut self, owner: u32, amount: f32) {
        self.log.push(format!("drain {owner:#x} {amount}"));
    }
    async fn replicate(&mut self, _: u32, bits: u32) {
        self.log.push(format!("replicate {bits:#x}"));
    }
    async fn team_rate(&mut self, team: u16) -> f32 {
        self.log.push(format!("team {team}"));
        2.0
    }
    async fn shield_effect(&mut self, _: u32) {
        self.log.push("shield effect".into());
    }
    async fn recharge_effect(&mut self, _: u32, effect: u32) {
        self.log.push(format!("recharge effect {effect:#x}"));
    }
    async fn stun_holds(&mut self) -> bool {
        self.log.push("stun holds".into());
        self.holds
    }
    fn recharge_steps(&self) -> Arc<DamageSteps> {
        Arc::new(self.steps.clone())
    }
    fn recharge_model(&mut self) -> MovementModel {
        self.model
    }
    fn recharge_definition(&self) -> u32 {
        0xe100_0001
    }
    fn recharge_format(&self, _: u32) -> TagFormat {
        self.format
    }
    fn recharge_tags(&self) -> Option<&dyn TagBytes> {
        Some(&NoTags)
    }
    async fn recent_damage(&mut self, call: Recent) -> u32 {
        self.log.push(format!("recent {} {:#x}", call.flag, call.word));
        self.recents.push(call);
        self.recent
    }
}

fn run(f: &mut Fake) -> u32 {
    block_on(update(f))
}

/// A shield below its ceiling, running, with a rate of two a second.
fn shielded() -> Fake {
    let mut f = Fake::new();
    f.body.set_shield_vitality(1.0);
    f.body.set_shield(0.25);
    f.info.set_shield_rate(2.0);
    f.info.set_effect(0xabcd);
    f
}

fn recent_calls(f: &Fake) -> usize {
    f.log.iter().filter(|l| l.starts_with("recent")).count()
}

#[test]
fn no_damage_information_ends_with_zero() {
    let mut f = Fake::new();
    f.info_ptr = 0;
    assert_eq!(run(&mut f), 0);
    assert_eq!(f.log, ["info"]);
}

#[test]
fn the_black_eye_holds_a_players_shield_in_the_campaign() {
    let mut f = Fake::new();
    f.kind = 0;
    f.mode = 1;
    f.black_eye = true;
    f.body.set_player(0xe100_0000);
    run(&mut f);
    assert_eq!(f.body.stun(), 0xa);

    // Not in the campaign, or not a unit, or no player: untouched.
    for (kind, mode, player) in [(0, 2, 0xe100_0000), (2, 1, 0xe100_0000), (0, 1, NONE)] {
        let mut f = Fake::new();
        (f.kind, f.mode, f.black_eye) = (kind, mode, true);
        f.body.set_player(player);
        run(&mut f);
        assert_eq!(f.body.stun(), 0, "{kind} {mode} {player:#x}");
    }
}

#[test]
fn an_idle_object_asks_both_accumulators_and_answers_what_they_answer() {
    let mut f = Fake::new();
    f.recent = 0xaabb_cc00;
    assert_eq!(run(&mut f), 0xaabb_cc00);
    assert_eq!(f.recents.len(), 2);
    let (body, shield) = (f.recents[0], f.recents[1]);
    assert_eq!((body.count, body.pending, body.sum), (BODY + 0x109, BODY + 0x100, BODY + 0xf8));
    assert_eq!((shield.count, shield.pending, shield.sum), (BODY + 0x108, BODY + 0xfc, BODY + 0xf4));
    assert_eq!((body.actor, body.flag, body.word), (0, 0, 0));

    // The accumulator's answer joins the changed byte.
    let mut f = Fake::new();
    f.recent = 0x0000_0100 | 0x80;
    assert_eq!(run(&mut f), 0x180);
}

#[test]
fn the_flag_words_carry_the_frames_leftovers() {
    // The body is depleted: bit 2, so the first accumulator's flag is 1; the
    // shield's flag is bit 3.
    let mut f = Fake::new();
    f.body.set_flags(flags::DEPLETED | flags::SHIELD_EFFECT);
    run(&mut f);
    assert_eq!((f.recents[0].flag, f.recents[0].word), (1, 1));
    assert_eq!((f.recents[1].flag, f.recents[1].word), (1, 1));

    // A run that writes only the low byte carries the stack's own leftover
    // in the high ones (`d65a1` stores `al`, the push reads the dword).
    let mut f = Fake::new();
    f.frame = 0x1234_5600;
    f.body.set_flags(flags::DEPLETED);
    run(&mut f);
    assert_eq!(f.recents[0].word, 0x1234_5601);
}

#[test]
fn bit_eleven_folds_the_shields_accumulator_instead() {
    let mut f = Fake::new();
    f.recent = 1;
    f.body.set_flags(flags::SHIELD_SUMS | 0x1200);
    f.body.set_shield_count(2);
    f.body.set_shield_sum(1.5);
    f.body.set_shield_pending(0.25);
    // `eax` is the flags' high byte over one.
    assert_eq!(run(&mut f), 0x1a01);
    assert_eq!(recent_calls(&f), 1);
    assert_eq!((f.body.shield_count(), f.body.shield_sum()), (1, 1.75));

    // A count that is not positive leaves the sums alone.
    let mut f = Fake::new();
    f.body.set_flags(flags::SHIELD_SUMS);
    f.body.set_shield_count(0x80);
    f.body.set_shield_sum(1.5);
    run(&mut f);
    assert_eq!((f.body.shield_count(), f.body.shield_sum()), (0x80, 1.5));
}

#[test]
fn a_shield_below_its_ceiling_recharges_by_the_tick_and_is_replicated() {
    let mut f = shielded();
    f.body.set_flags(flags::RECHARGE_EFFECT);
    // 0.25 + 0.5 s * 2 per second is over the ceiling of one: clamped, the
    // effect bit cleared, nothing marked changed.
    assert_eq!(run(&mut f), 0);
    assert_eq!((f.body.shield(), f.flags()), (1.0, 0));
    assert_eq!(f.log[..2], ["info", "replicate 0x80"]);
}

#[test]
fn a_recharge_under_the_ceiling_keeps_the_sum_and_marks_the_change() {
    let mut f = shielded();
    f.info.set_shield_rate(0.5);
    f.body.set_flags(flags::RECHARGE_EFFECT);
    f.recent = 0;
    assert_eq!(run(&mut f), 1);
    assert_eq!(f.body.shield(), 0.5);
    assert_eq!(f.flags(), flags::RECHARGE_EFFECT);
    assert_eq!(f.log, ["info", "replicate 0x80", "recent 0 0x0", "recent 0 0x0"]);
}

#[test]
fn the_first_recharge_starts_the_effects_once() {
    let mut f = shielded();
    f.info.set_shield_rate(0.5);
    f.kind = 0;
    f.body.set_team(3);
    f.body.set_flags(flags::SHIELD_EFFECT);
    run(&mut f);
    // A unit's rate is scaled by its team's (two).
    assert_eq!(f.body.shield(), 0.75);
    assert_eq!(
        f.log[..6],
        ["info", "team 3", "shield effect", "owner Recharge", "recharge effect 0xabcd", "replicate 0x80"]
    );
    assert_eq!(f.flags() & (flags::SHIELD_EFFECT | flags::RECHARGE_EFFECT), flags::RECHARGE_EFFECT);
}

#[test]
fn a_shield_stun_counts_down_unless_the_timers_hold() {
    let mut f = shielded();
    f.body.set_stun(5);
    run(&mut f);
    assert_eq!(f.body.stun(), 4);
    assert!(f.log.contains(&"stun holds".to_string()) && f.log.contains(&"replicate 0x80".to_string()));

    let mut f = shielded();
    f.body.set_stun(5);
    f.holds = true;
    run(&mut f);
    assert_eq!(f.body.stun(), 5);

    // The cap does not count.
    let mut f = shielded();
    f.body.set_stun(0x7fff);
    run(&mut f);
    assert_eq!(f.body.stun(), 0x7fff);
}

#[test]
fn a_full_shield_clears_its_effect_bit() {
    let mut f = shielded();
    f.body.set_shield(1.0);
    f.body.set_flags(flags::RECHARGE_EFFECT);
    run(&mut f);
    assert_eq!(f.flags(), 0);
}

#[test]
fn the_overshield_charges_to_its_cap() {
    let mut f = shielded();
    f.body.set_shield(1.5);
    f.body.set_flags(flags::OVERSHIELD);
    run(&mut f);
    // 10 / (2 * 10) a tick.
    assert_eq!(f.body.shield(), 2.0);
    assert_eq!(f.flags(), flags::OVERSHIELD | flags::RECHARGE_EFFECT);

    f.body.set_shield(2.75);
    f.body.set_flags(flags::OVERSHIELD | flags::RECHARGE_EFFECT);
    run(&mut f);
    assert_eq!((f.body.shield(), f.flags()), (3.0, 0));
}

#[test]
fn the_overshield_drains_toward_the_ceiling() {
    // Above one: the drain takes `10 / (2 * 2)` and replicates.
    let mut f = shielded();
    f.body.set_shield(5.0);
    f.body.set_flags(flags::RECHARGE_EFFECT);
    run(&mut f);
    assert_eq!(f.body.shield(), 2.5);
    assert_eq!(f.flags(), 0);
    assert_eq!(f.log[..4], ["info", "overshield owner", "drain 0x1234 2.5", "replicate 0x80"]);

    // Less than the step above one: down to the ceiling, the rest drained.
    let mut f = shielded();
    f.body.set_shield(2.0);
    run(&mut f);
    assert_eq!(f.body.shield(), 1.0);
    assert_eq!(f.log[2], "drain 0x1234 1");
}

#[test]
fn a_depleted_body_runs_no_shield() {
    let mut f = shielded();
    f.body.set_flags(flags::DEPLETED);
    run(&mut f);
    assert_eq!(f.body.shield(), 0.25);
    assert_eq!(f.log, ["info", "recent 1 0x1", "recent 0 0x0"]);
}

#[test]
fn a_players_ceiling_is_its_rate_in_game_mode_two() {
    let mut f = shielded();
    f.kind = 0;
    f.body.set_player(0xe100_0000);
    f.body.set_shield(0.25);
    run(&mut f);
    assert_eq!(f.log[1], "player rate 0xe1000000 2");
    // 0.25 + 0.5 * 2 = 1.25, over the ceiling of 0.5: clamped.
    assert_eq!(f.body.shield(), 0.5);
}

#[test]
fn a_pending_kill_builds_the_owner_depletes_and_clears_its_bit() {
    let mut f = Fake::new();
    f.body.set_flags(flags::PENDING_KILL | flags::DEPLETED);
    f.deplete = 0x1234_5678;
    run(&mut f);
    assert_eq!(f.log[..3], ["info", "owner Kill", "deplete"]);
    assert_eq!(f.flags(), flags::DEPLETED);
}

#[test]
fn pending_damage_goes_to_the_guest_outside_network_mode_four() {
    let mut f = Fake::new();
    f.body.set_flags(flags::PENDING_A | flags::PENDING_C | flags::DEPLETED);
    run(&mut f);
    // The high byte of the flags and the second kind's bit: `0x405 >> 10`.
    assert_eq!(f.log[1], "pending 0x400 0x1");
    assert_eq!(f.flags(), flags::DEPLETED);

    let mut f = Fake::new();
    f.network = 4;
    f.body.set_flags(flags::PENDING_B);
    run(&mut f);
    assert!(!f.log.iter().any(|l| l.starts_with("pending")));
    assert_eq!(f.flags(), 0, "cleared all the same");
}

#[test]
fn the_deplete_callees_high_bytes_reach_the_pending_words() {
    let mut f = Fake::new();
    f.body.set_flags(flags::PENDING_KILL | flags::PENDING_B);
    f.deplete = 0xabcd_0000;
    run(&mut f);
    // `0xabcd0040 >> 10` is `0x2af340`; the mask keeps bit 0 and the high bytes.
    assert_eq!(f.log[3], "pending 0xabcd0001 0x2af300");
}

fn counted(count: u16, kind: u16) -> DamageSection {
    let mut s = DamageSection::default();
    s.set_word(count << 3 | kind);
    s
}

#[test]
fn a_section_counts_down_and_acts_when_it_reaches_zero() {
    let mut f = Fake::new();
    f.info.set_count(1);
    f.body.set_sections_size(8);
    f.sections = vec![counted(2, 5)];
    run(&mut f);
    assert_eq!(f.sections[0].word(), 1 << 3 | 5);
    assert!(!f.log.iter().any(|l| l.starts_with("check")));

    run(&mut f);
    assert_eq!(f.sections[0].word(), 5);
    assert_eq!(f.log.iter().filter(|l| l.starts_with("check")).count(), 1);
    assert!(f.log.contains(&"check 0 5".to_string()) && f.log.contains(&"damage 0 5".to_string()));
}

#[test]
fn a_sections_effects_and_destruction_follow_its_record() {
    let mut f = Fake::new();
    f.info.set_count(1);
    f.body.set_sections_size(8);
    f.sections = vec![counted(1, 2)];
    f.out = SectionOut { effects: 0x0001_0000, tail: 0x0000_0002, flags: 4 };
    run(&mut f);
    assert_eq!(f.log[1..5], ["check 0 2", "damage 0 2", "effects 0x10000 0x2", "destroyed"]);

    // No effect word and a failed check do nothing more.
    let mut f = Fake::new();
    f.info.set_count(1);
    f.body.set_sections_size(8);
    f.sections = vec![counted(1, 0)];
    f.out = SectionOut { effects: 0x0001_0000, ..SectionOut::default() };
    f.check = false;
    run(&mut f);
    assert_eq!(f.log[..2], ["info", "check 0 0"]);
}

#[test]
fn no_sections_without_a_definition_count() {
    let mut f = Fake::new();
    f.body.set_sections_size(8);
    f.sections = vec![counted(1, 0)];
    run(&mut f);
    assert_eq!(f.sections[0].word(), 1 << 3);
    assert_eq!(f.log[0], "info");
}

fn decaying(level: u8, timer: u16) -> Fake {
    let mut f = Fake::new();
    f.info.set_count(1);
    f.body.set_health(1.0);
    f.body.set_sections_size(8);
    let mut s = DamageSection::default();
    s.set_level(level);
    s.set_timer(timer);
    f.sections = vec![s];
    let mut d = SectionDefinition::default();
    d.set_rate(0.5);
    f.definitions = vec![d];
    f
}

#[test]
fn a_decaying_section_loses_level_by_the_rounded_amount() {
    // 0.5 s * 0.5 * 100 = 25.
    let mut f = decaying(200, 0);
    assert_eq!(run(&mut f), 1);
    assert_eq!(f.sections[0].level(), 175);

    // A level at or under the amount clears.
    let mut f = decaying(25, 0);
    run(&mut f);
    assert_eq!(f.sections[0].level(), 0);

    // A timer counts first.
    let mut f = decaying(200, 3);
    run(&mut f);
    assert_eq!((f.sections[0].level(), f.sections[0].timer()), (200, 2));
}

#[test]
fn a_section_past_the_definitions_counts_its_timer_down_too() {
    let mut f = decaying(10, 0);
    f.info.set_count(0);
    // With no definitions, the whole section pass is skipped; the decay pass
    // still reads the count and counts the timer down.
    f.body.set_sections_size(8);
    run(&mut f);
    assert_eq!(f.sections[0].timer(), 0xffff);
}

#[test]
fn a_depleted_body_does_not_decay() {
    let mut f = decaying(200, 0);
    f.body.set_flags(flags::DEPLETED);
    run(&mut f);
    assert_eq!(f.sections[0].level(), 200);
}

fn regenerating() -> Fake {
    let mut f = Fake::new();
    f.body.set_health(1.0);
    f.body.set_vitality(0.25);
    f.info.set_vitality_ceiling(1.0);
    f.info.set_vitality_rate(0.5);
    f
}

#[test]
fn the_body_regenerates_by_the_tick_and_is_replicated() {
    let mut f = regenerating();
    assert_eq!(run(&mut f), 1);
    assert_eq!(f.body.vitality(), 0.5);
    assert_eq!(f.flags(), flags::BODY_RECHARGING);
    assert_eq!(f.log[..2], ["info", "replicate 0x40"]);

    // At the ceiling the effect bit clears and nothing changed.
    let mut f = regenerating();
    f.body.set_vitality(0.9);
    f.info.set_vitality_rate(10.0);
    f.body.set_flags(flags::BODY_RECHARGING);
    assert_eq!(run(&mut f), 0);
    assert_eq!((f.body.vitality(), f.flags()), (1.0, 0));
}

#[test]
fn an_actors_record_replaces_the_informations_rates() {
    let mut f = regenerating();
    f.kind = 0;
    f.body.set_actor(0xa000_0001);
    f.body.set_team(7);
    f.actor.set_vitality_ceiling(2.0);
    f.actor.set_vitality_rate(1.0);
    run(&mut f);
    assert_eq!(f.log[..3], ["info", "actor 0xa0000001", "team 7"]);
    // 0.25 + 0.5 * 1 * 2 (the team).
    assert_eq!(f.body.vitality(), 1.25);
}

#[test]
fn a_regeneration_stun_counts_down_unless_the_timers_hold() {
    let mut f = regenerating();
    f.body.set_regen_stun(4);
    assert_eq!(run(&mut f), 1);
    assert_eq!((f.body.regen_stun(), f.body.vitality()), (3, 0.25));
    assert!(f.log.contains(&"replicate 0x40".to_string()));

    let mut f = regenerating();
    f.body.set_regen_stun(4);
    f.holds = true;
    assert_eq!(run(&mut f), 0);
    assert_eq!(f.body.regen_stun(), 4);
}

#[test]
fn a_dead_or_depleted_body_does_not_regenerate() {
    for (health, bits) in [(0.0, 0), (1.0, flags::DEPLETED), (f32::NAN, 0)] {
        let mut f = regenerating();
        f.body.set_health(health);
        f.body.set_flags(bits);
        run(&mut f);
        assert_eq!(f.body.vitality(), 0.25, "{health} {bits:#x}");
    }
}

/// A biped in a Halo 3 match whose definition is in Halo 3's format, with a
/// step registered that answers a fixed recharge.
fn routed(shield: Phase, body: Phase) -> Fake {
    let mut f = shielded();
    f.kind = 0;
    f.model = MovementModel::Halo3;
    f.format = TagFormat::Halo3;
    let answer = Applied { vitals: Vitals { body: 0.75, shield: 0.5, body_stun: 7, shield_stun: 9 }, ..FakeStep::NO_HIT };
    f.steps.register(Arc::new(FakeStep { model: MovementModel::Halo3, applied: answer, shield, body }));
    f.body.set_health(45.0);
    f.body.set_vitality(0.25);
    f
}

#[test]
fn a_claimed_biped_recharges_through_the_registered_step_and_not_halo_2s() {
    let mut f = routed(Phase::Charging, Phase::Charging);
    f.body.set_stun(3);
    assert_eq!(run(&mut f), 1);
    // The step's numbers are the object's; Halo 2's rate (2 a second) and
    // team rate never ran.
    assert_eq!((f.body.shield(), f.body.vitality(), f.body.stun(), f.body.regen_stun()), (0.5, 0.75, 9, 7));
    assert!(!f.log.iter().any(|l| l.starts_with("team")), "{:?}", f.log);
    // What Halo 2's update keeps around the recharge is kept: the effect
    // once, the flags, the replication of each.
    assert!(f.log.contains(&"recharge effect 0xabcd".to_string()), "{:?}", f.log);
    assert_ne!(f.flags() & flags::RECHARGE_EFFECT, 0);
    assert_ne!(f.flags() & flags::BODY_RECHARGING, 0);
    assert!(f.log.contains(&"replicate 0x80".to_string()) && f.log.contains(&"replicate 0x40".to_string()));
}

#[test]
fn a_shield_that_reaches_its_ceiling_ends_its_effect_and_a_stunned_one_holds_the_effect_off() {
    let mut f = routed(Phase::Done, Phase::Idle);
    f.body.set_flags(flags::RECHARGE_EFFECT | flags::SHIELD_CHARGING);
    run(&mut f);
    assert_eq!(f.flags() & (flags::RECHARGE_EFFECT | flags::SHIELD_CHARGING), 0);

    let mut f = routed(Phase::Stunned, Phase::Idle);
    f.body.set_flags(flags::RECHARGE_EFFECT);
    run(&mut f);
    assert_eq!(f.flags() & flags::RECHARGE_EFFECT, 0);
    assert!(f.log.contains(&"replicate 0x80".to_string()));
}

#[test]
fn the_step_is_only_asked_when_the_match_the_kind_and_the_format_say_so() {
    // Each of these runs Halo 2's recharge: the shield gains 0.5 s * 2 a
    // second * the team's 2, clamped at one, and the step's 0.5 never lands.
    let cases: [(&str, fn(&mut Fake)); 4] = [
        ("a Halo 2 match", |f| f.model = MovementModel::Halo2),
        ("a vehicle", |f| f.kind = 1),
        ("a Halo 2 definition", |f| f.format = TagFormat::Halo2),
        ("a Halo 1 match", |f| f.model = MovementModel::Halo1),
    ];
    for (what, make) in cases {
        let mut f = routed(Phase::Charging, Phase::Charging);
        make(&mut f);
        run(&mut f);
        assert_eq!(f.body.shield(), 1.0, "{what}");
        assert!(f.log.iter().any(|l| l.starts_with("team")), "{what}: {:?}", f.log);
    }
}

#[test]
fn a_depleted_claimed_biped_is_the_steps_to_recharge_or_not() {
    // The host does not stop a dead object: the step is told it is dead
    // (`Tick::dead`) and answers; this one answers a recharge.
    let mut f = routed(Phase::Charging, Phase::Charging);
    f.body.set_flags(flags::DEPLETED);
    run(&mut f);
    assert_eq!((f.body.shield(), f.body.vitality()), (0.5, 0.75));
    assert_ne!(f.flags() & flags::DEPLETED, 0);
}
