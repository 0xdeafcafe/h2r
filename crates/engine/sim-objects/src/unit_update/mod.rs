//! The unit update as typed systems (docs/engine/sim-world/sim-world-design.md, slice
//! K1): `c6b30` (the unit descriptor's slot `+40`) and the bodies it calls
//! that are typed here, each over the object table through
//! [`ObjectCore`](crate::ObjectCore) and [`UnitPart`](crate::UnitPart)
//! accessors, with no guest register, stack slot or address. They are
//! retail's code block by block, written as the values it computes rather
//! than the registers it computes them in:
//!
//! | Retail | System | Module |
//! |---|---|---|
//! | `c6b30` | [`update`] | this one |
//! | `c6740` | [`timers`] | [`timers`] |
//! | `c6810` | [`camo`] | [`camo`] |
//! | `c6990`, `d0620`, `d0690` | [`team`], [`SeatWalk`] | [`team`] |
//! | `c85c0` | [`idle`] | [`idle`] |
//! | `114c60` | [`dialogue`] | [`dialogue`] |
//! | `c50a0` | [`light`] | [`light`] |
//! | `c5eb0`, `ce0c0` | [`seats`], [`refresh`] | [`seats`] |
//! | `c58f0` | [`state`] | [`state`] |
//! | `c49b0` | [`control`] | [`control`] |
//! | `c60c0`, `cba50` | [`movement`], [`clamp`] | [`movement`], [`clamp`] |
//! | `c7840`, `c7300`, `c75d0`, `c7750` | [`aim`] | [`aim`] |
//! | `111650` (K2) | [`animation_state`] | [`anim`] |
//! | `10f720`, `1143d0`, `113d20`, `113d60`, `d1540`, `cffc0`, `d0d20`, `d0c10`, `d1080` | [`leaves`] | [`leaves`] |
//! | `b9fc0`, `1420f0`, `11d000`, `11ce20`, `1201a0`, `11f0d0` | [`world`] | [`world`] |
//! | `d0080` | [`seat_facing::seat_facing`] | [`seat_facing`] |
//! | `110ab0`, `c70b0` | [`weapon_hold::weapon_hold`] | [`weapon_hold`] |
//! | `cc010` (with `10f630`) | [`contact::contact_test`], over a [`Callout`](crate::callout::Callout) host | [`contact`] |
//! | `ca0b0` | [`damage_response::damage_response`], over a [`Callout`](crate::callout::Callout) host | [`damage_response`] |
//! | `10dc70`, `10eaf0`, `10ee70`, `10eea0`, `110fc0`, `111010`, `113910`, `10ee20`, `10eef0` | [`anim_leaves`], over guest memory or a [`Callout`](crate::callout::Callout) host | [`anim_leaves`] |
//! | `1103a0` | [`anim_state::name_allowed`], over a [`Callout`](crate::callout::Callout) host | [`anim_state`] |
//! | `10ff40` | [`anim_request::slot_request`], over a [`Callout`](crate::callout::Callout) host | [`anim_request`] |
//! | `114330` | [`anim_request::channel_restart`], over a [`Callout`](crate::callout::Callout) host | [`anim_request`] |
//! | `10f430` (with `1137b0`) | [`anim_notice::notice`], over a [`Callout`](crate::callout::Callout) host | [`anim_notice`] |
//! | `cd0c0` | [`weapon_add::add_weapon`], over a [`Callout`](crate::callout::Callout) host | [`weapon_add`] |
//! | `c5740` (with `c5340`), `c5890` | [`camo_switch::camo_set`], [`camo_switch::state_sound`], over a [`Callout`](crate::callout::Callout) host | [`camo_switch`] |
//!
//! A system reaches everything outside the object table through a
//! [`UnitHost`]: the stores the table does not hold (the players' team, the
//! actors' team, the vehicle definition's seat flags, the tick, the skull
//! gate) are reads, and every guest function a system calls is an `async`
//! method of the host, the one place a system waits. The engine's host is a
//! `World` row's `Callouts` (docs/engine/sim-world/sim-world.md, "World rows and
//! callouts"): a callout scatters the table's dirty slots, calls the guest,
//! and imports what it wrote, so a system re-reads a record after each
//! callout and never holds one across it.
//!
//! The movement `c60c0` is typed here too ([`movement`], with the clamp
//! `cba50` in [`clamp`], the aim update `c7840` and its callees `c7300`,
//! `c75d0` and `c7750` in [`aim`], and the x87 steps and the normalise
//! `30bf0` in `fx`); the unit's frame `b9fc0`, the matrix `1420f0`, the
//! perpendicular `11d000`, the angle `11ce20`, the projection `1201a0` and
//! the world turn `11f0d0` are typed in [`world`]. Its one guest callee is
//! the wake `bba20`, a host callout. A callee a host does not know panics
//! by name.

use guest_layout::Datum;

use crate::table::ObjectTable;
use crate::{ObjectCore, ObjectRecord};

pub mod aim;
pub mod anim;
pub mod anim_leaves;
pub mod anim_notice;
pub mod anim_request;
pub mod anim_state;
pub mod camo;
pub mod camo_switch;
pub mod clamp;
pub mod contact;
pub mod control;
pub mod damage_response;
pub mod detach;
pub mod dialogue;
pub(crate) mod fx;
pub mod idle;
pub mod leaves;
pub mod light;
pub mod movement;
pub mod seat_facing;
pub mod seats;
pub mod state;
pub mod team;
pub mod timers;
pub mod weapon_add;
pub mod weapon_hold;
pub mod world;

#[cfg(test)]
mod anim_tests;
#[cfg(test)]
mod tests;

pub use anim::{AnimHost, SeatFrame, animation_state};
pub use camo::camo;
pub use clamp::clamp;
pub use control::control;
pub use dialogue::dialogue;
pub use idle::idle;
pub use light::light;
pub use movement::movement;
pub use seats::{ControlFrame, refresh, seats};
pub use state::state;
pub use team::{SeatWalk, team};
pub use timers::timers;

/// An idle pose's lines: how many poses there are, the line a pose starts
/// and the line the pose ends with (all-ones for none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleLines {
    pub count: i32,
    pub begin: u32,
    pub end: u32,
}

/// The image's constants of the aim update (`c7840`, `c7300`, `c75d0`,
/// `c7750`): the turn (`[0x43f17c]`), the span that wraps a yaw
/// (`[0x45ddfc]`), one and minus one (`[0x45dbc0]`, `[0x45dbcc]`), the
/// epsilon (`[0x45dbdc]`), the bounds that fold a yaw difference
/// (`[0x45dddc]`, `[0x45df50]`), the half and the two the profiles scale
/// by (`[0x45dbbc]`, `[0x45dc0c]`), the quadratic's factor (`[0x45dc10]`)
/// and the length under which an axis has nothing to walk (`[0x45dc70]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimConstants {
    pub tau: f32,
    pub wrap_span: f32,
    pub one: f32,
    pub neg_one: f32,
    pub small: f32,
    pub hi: f32,
    pub lo: f32,
    pub half: f32,
    pub two: f32,
    pub c10: f32,
    pub tiny: f32,
}

/// What the unit systems need beyond the object table: reads of stores the
/// table does not hold, and the guest functions they call.
#[allow(async_fn_in_trait)]
pub trait UnitHost {
    fn table(&self) -> &ObjectTable;
    fn table_mut(&mut self) -> &mut ObjectTable;

    // The grenade seam (`crate::grenade_steps`; docs/games/h3/weapon-sim.md,
    // "Grenade slots"). A host that answers none of it runs Halo 2's two
    // slots.
    /// The grenade steps games registered; the process's registry unless a
    /// host holds its own.
    fn grenade_steps(&self) -> std::sync::Arc<crate::grenade_steps::GrenadeSteps> {
        crate::grenade_steps::registered()
    }
    /// The match's movement model, which enables a registered grenade step;
    /// the first call of a match seals it against a rules override
    /// ([`crate::movement`]).
    fn grenade_model(&mut self) -> crate::movement::MovementModel {
        crate::movement::resolve()
    }
    /// The format of the match's globals (`sim_tags::formats`): its home is
    /// the globals' model word the grenade router reads.
    fn grenade_format(&self) -> sim_tags::formats::TagFormat {
        sim_tags::formats::TagFormat::Halo2
    }
    /// What a grenade step reaches (its store and the globals' grenade
    /// table); `None` when the host holds none, and the step is unported.
    fn grenade_host(&mut self) -> Option<&mut dyn crate::grenade_steps::GrenadeStepHost> {
        None
    }
    /// The unit pressed the use button (the flashlight's toggle bit): a
    /// game's equipment step deploys what its slot holds
    /// (`crate::equipment_steps`). A host with no equipment does nothing.
    async fn equipment_use(&mut self, _unit: Datum) {}
    /// A game hooks the guest's dialogue update `114c60` or integrated
    /// light `c50a0` (a feature kept that body with `calls_guest`): the host
    /// runs the guest body, through its hook chain, and answers true. False
    /// (the default) runs the typed kernel. For the light, [`update`] runs
    /// the kernel as well outside the campaign, where retail's body does
    /// nothing.
    async fn dialogue_guest(&mut self, _unit: Datum) -> bool {
        false
    }
    /// As [`UnitHost::dialogue_guest`], for the integrated light `c50a0`.
    async fn light_guest(&mut self, _unit: Datum) -> bool {
        false
    }

    // Reads.
    /// The game time's tick length in seconds (`[[0x510c54] + 4]`).
    fn tick_seconds(&self) -> f32;
    /// Whether the Assassins skull applies: the campaign, or the gate a
    /// Firefight host answers, and the skull's byte on.
    fn assassins(&self) -> bool;
    /// The team of the player `player` names (a signed byte at the player's
    /// `+0xc0`).
    fn player_team(&self, player: Datum) -> i16;
    /// The team of the actor `actor` names (the word at the actor's `+0x24`).
    fn actor_team(&self, actor: Datum) -> i16;
    /// Whether seat `seat` of the vehicle definition `vehicle` has bit 11
    /// of its record flags (the definition's seat block at `+0x1cc`, `0xb0`
    /// bytes a seat) set.
    fn seat_is_primary(&self, vehicle: Datum, seat: i16) -> bool;
    /// The second camouflage blend's change a second (`[0x45dc64]`).
    fn camo_blend_rate(&self) -> f32;
    /// The game time's tick rate (the word at `[[0x510c54] + 2]`).
    fn tick_rate(&self) -> i16;
    /// The game is the campaign (the options mode at `[0x4f5740]+8` is 1).
    fn campaign(&self) -> bool;
    /// The player record's byte at `+0x88` is 1.
    fn player_flag(&self, player: Datum) -> bool;
    /// The Envy skull's byte is on.
    fn envy(&self) -> bool;
    /// The game is paused (the byte `[0x5107e8]` points at).
    fn paused(&self) -> bool;
    /// The image's constants of the light and dialogue: the light's timer
    /// (`[0x45dc10]`), the tick-rate scales of its rise (`[0x45dc5c]`) and
    /// fall (`[0x44ae88]`), the dialogue's refill scale (`[0x43ff08]`) and
    /// its drift step's bounds (`[0x445630]`, `[0x45dc68]`).
    fn light_timer(&self) -> f32;
    fn light_on_scale(&self) -> f32;
    fn light_off_scale(&self) -> f32;
    fn dialogue_scale(&self) -> f32;
    fn dialogue_step(&self) -> (f32, f32);
    /// The definition `def` of a unit has its unpowered bit (`+0xbc`,
    /// bit 11).
    fn unit_unpowered(&self, def: Datum) -> bool;
    /// The seconds of each of the definition's powered seats (the first
    /// float of the 8-byte entries at `+0x1bc`, `+0x1b8` of them).
    fn powered_seats(&self, def: Datum) -> Vec<f32>;
    /// The flags word of seat `seat` of the vehicle definition `vehicle`
    /// (the definition's seat block at `+0x1cc`, `0xb0` bytes a seat).
    fn seat_flags(&self, vehicle: Datum, seat: i16) -> u32;
    /// The five names `c7070` compares an animation overlay with (the
    /// image's table at `0x467430`).
    fn link_names(&self) -> [u32; 5];
    /// The ramp limits `f42f0` compares the ramp's age with: the first for
    /// ramp kinds 1 and 2 (`[0x4678c0]`), the second for kind 3
    /// (`[0x4678bc]`).
    fn ramp_limits(&self) -> (f32, f32);
    /// The seconds the biped's landing delay is (`[0x45df20]`).
    fn landing_seconds(&self) -> f32;
    /// The game's options mode (`[0x4f5740] + 8`).
    fn game_mode(&self) -> u32;
    /// The game's phase byte (`[0x4f5740] + 0xc`).
    fn game_phase(&self) -> u8;
    /// The control refresh's blend weights, the second pair after a reset
    /// (`[0x45dd1c]`, `[0x44ae90]`; `[0x45ddac]`, `[0x45dc1c]`).
    fn blend_weights(&self, reset: bool) -> (f32, f32);
    /// The flags word the camouflage's event is called with (the image's
    /// immediate at `c6919`).
    fn camo_event_flags(&self) -> u32;

    /// The store's path of the tag definition `def`, as a game's detach
    /// rule names it; none when the map holds no path for it.
    fn tag_path(&self, _def: Datum) -> Option<String> {
        None
    }
    /// The rounds the turret `vehicle`'s first weapon holds.
    fn turret_ammo(&self, _vehicle: Datum) -> crate::detach_rules::Ammo {
        crate::detach_rules::Ammo::default()
    }
    /// The unit's own exit from its vehicle, as a press of the action would
    /// make it (`e68c0`, action `0x1e`): what a short press of a detachable
    /// seat's action does once it is released ([`detach`]).
    async fn exit_request(&mut self, _unit: Datum) {}
    /// The detach of the turret `vehicle` torn off by `unit`: exits the
    /// seat, deletes the turret and gives the unit the weapon `detach`
    /// names with its rounds ([`detach`]).
    async fn detach_apply(&mut self, _unit: Datum, _vehicle: Datum, _detach: &crate::detach_rules::Detach) {}

    /// The game time's tick count (`[[0x510c54] + 8]`).
    fn game_time(&self) -> u32;
    /// The unit definition's flags word (`+0xbc`).
    fn unit_def_flags(&self, def: Datum) -> u32;
    /// The idle pose lines of a weapon definition (the count a signed
    /// word at `+0x1fe`, the lines at `+0x270` and `+0x278`).
    fn weapon_idle_lines(&self, def: Datum) -> IdleLines;
    /// The idle pose lines of the globals (the block `+0x134` of the
    /// globals tag: the count at `+0xb8`, the lines at `+0xc8`, `+0xd0`).
    fn globals_idle_lines(&self) -> IdleLines;

    /// The constant vectors the image points at (`[0x4687a4]`,
    /// `[0x4687a8]`).
    fn vector_a4(&self) -> [f32; 3];
    fn vector_a8(&self) -> [f32; 3];
    /// The tick-rate scale of the timed toggle (`[0x45dc20]`) and the
    /// image's small epsilon (`[0x45dbdc]`).
    fn rate_scale(&self) -> f32;
    fn small(&self) -> f32;
    /// The byte at `+6` of the player globals is set.
    fn player_globals_flag(&self) -> bool;
    /// The two names that make a driver (the immediates at `c4cf5` and
    /// `c4cfd`) or a gunner (`c4dfd` and `c4e05`) answer by their state.
    fn driver_names(&self) -> (u32, u32);
    fn gunner_names(&self) -> (u32, u32);
    /// The definition's ramp floats (`+0x1d4`, `+0x1d8`, `+0x1dc`,
    /// `+0x1e0`).
    fn unit_ramp(&self, def: Datum) -> [f32; 4];
    /// The parent's node matrix the unit rides: nine floats, row-major
    /// from the matrix's `+4`, at the parent's body plus its signed nodes
    /// offset (`+0x116`) and the signed node byte scaled by `0x34`
    /// (`c4aa0`'s `movsx` and `imul`, `c4ac2`'s sum). Either sign leaves
    /// the parent's body, so a host that can reads the floats from the
    /// guest; the default reads the record, and panics outside it.
    fn node_matrix(&self, parent: Datum, node: i8) -> [f32; 9] {
        let p = rec(self.table(), "control", parent.raw());
        let m = i64::from(p.field(ObjectCore::NODES_OFFSET)) + i64::from(node) * 0x34 + 4;
        let mut out = [0.0; 9];
        for (k, f) in out.iter_mut().enumerate() {
            let at = m + 4 * k as i64;
            let w = usize::try_from(at).ok().and_then(|a| p.body.get(a..a + 4)).unwrap_or_else(|| {
                panic!("unit_update::control: the node matrix word at body{at:+#x} is outside the {:#x}-byte body", p.body.len())
            });
            *f = f32::from_le_bytes(w.try_into().expect("four bytes"));
        }
        out
    }

    // Callouts: guest functions.
    /// `d0d20(unit)`: reads the unit's control ([`leaves::control_read`]).
    async fn control_read(&mut self, unit: Datum)
    where
        Self: Sized,
    {
        leaves::control_read(self, unit).await
    }
    /// The controller binding calls `d0d20` makes: `a94b0(eax unit)`,
    /// `a9440(eax unit, esi datum)`, `a7bc0(edx unit)` and `a9500(edi unit,
    /// ebx datum)`.
    async fn control_call(&mut self, _call: leaves::ControlCall, _unit: Datum, _datum: Datum) {
        panic!("unit_update: this host does not answer the controller binding calls")
    }
    /// `16bae0`: the player datum array (`[4e8c24]`) holds `datum` (its
    /// slot's salt is the datum's high half).
    fn player_datum_valid(&self, _datum: Datum) -> bool {
        panic!("unit_update: this host does not answer 16bae0")
    }
    /// `e69c0(ecx unit, edi n)`: clears unit state `n` and calls its
    /// descriptor's callback.
    async fn state_clear(&mut self, _unit: Datum, _n: u32) {
        panic!("unit_update: this host does not answer e69c0")
    }
    /// `e6900(eax unit, edi &{state, link, seat (u16), flag (u8), 1 (u8)})`.
    async fn state_apply(&mut self, _unit: Datum, _state: u32, _link: u32, _seat: u16, _flag: bool) {
        panic!("unit_update: this host does not answer e6900")
    }
    /// `b9dd0(eax object, esi &out)`: the object's world position.
    async fn object_position(&mut self, _object: Datum) -> [f32; 3] {
        panic!("unit_update: this host does not answer b9dd0")
    }
    /// `b8d30(parent, marker, 1)` with `ebx` an out block, `cl` 0: the
    /// marker's frame (thirteen floats at `+0x38` of the block), none when it
    /// answers 0.
    async fn marker_matrix(&mut self, _parent: Datum, _marker: u32) -> Option<[f32; 13]> {
        panic!("unit_update: this host does not answer b8d30")
    }
    /// The five floats `d1080` reads from a unit definition (`+0xf0`): the
    /// three gains and the two limits.
    fn control_gains(&self, _def: Datum) -> [f32; 5] {
        panic!("unit_update: this host does not answer the unit definition's gains")
    }
    /// The seat record `seat` of the vehicle definition `vehicle` (`+0x1cc`,
    /// `0xb0` bytes a seat): the marker name (`+8`) and the five floats at
    /// `+0x24`.
    fn seat_control(&self, _vehicle: Datum, _seat: i16) -> (u32, [f32; 5]) {
        panic!("unit_update: this host does not answer the vehicle seat's control")
    }
    /// `d0080(unit, &desired_facing)`: the facing a parent seat gives,
    /// written into the unit's `desired_facing` ([`seat_facing::seat_facing`]).
    async fn seat_facing(&mut self, unit: Datum)
    where
        Self: Sized,
    {
        seat_facing::seat_facing(self, unit).await
    }
    /// `1e3370(eax actor, ecx &desired_facing, esi &desired_facing, edi
    /// body) -> al`: the actor writes the unit's desired facing; whether it
    /// did.
    async fn actor_facing(&mut self, _unit: Datum, _actor: Datum) -> bool {
        panic!("unit_update: this host does not answer 1e3370")
    }
    /// The image's constants `d0080` reads.
    fn facing_constants(&self) -> seat_facing::Constants {
        panic!("unit_update: this host does not answer the seat facing's constants")
    }
    /// The game's random stream (`[[4e7408]]`): the seed becomes
    /// `seed * 0x19660d + 0x3c6ef35f`, and the draw is its high sixteen bits.
    fn random_draw(&mut self) -> u32 {
        panic!("unit_update: this host does not answer the random stream")
    }
    /// The animation graph's answer for `10f720`: `1daea0` resolves the
    /// graph `graph`'s element `packed` to its entry, and the entry's
    /// marker list (`+0x4c` count, `+0x50` words of a kind and a value) is
    /// scanned for the first of kind 0 (`flag` set, `1dae20`) or kind 1
    /// (`1dae50`): its value, `-1` for none.
    async fn animation_marker(&mut self, graph: Datum, packed: u32, flag: bool) -> i16;
    /// The two scales `10f720` multiplies the channel's time by (`[45dc6c]`,
    /// `[45dcfc]`).
    fn link_phase_scales(&self) -> (f32, f32);
    /// The two overlay names `1143d0` tests (the `imm32`s at `114410`,
    /// `114424`).
    fn stance_names(&self) -> (u32, u32);
    /// `1d9240(block, half)` with `bl` `up`: the animation step over the
    /// unit's channels block `+0x88`, the half the image's immediate at
    /// `c59e2` (down, `113d20`) or `c59fb` (up, `113d60`).
    async fn channel_step(&mut self, unit: Datum, up: bool);
    /// The flags word of a weapon definition (`+0x12c` of its tag).
    fn weapon_def_flags(&self, def: Datum) -> u32;
    /// The effect `cffc0` runs (`[[[4e034c] + 0x144] + 0x48]`), none when
    /// the globals name none.
    fn delay_effect(&self) -> Datum;
    /// `d6660(effect)` then `d7b80(&it, unit, -1, -1, -1, 0)`: builds the
    /// effect's notice and runs it on the unit.
    async fn delay_notice(&mut self, unit: Datum, effect: Datum);
    /// `110ab0(unit) -> al`: whether the unit's weapons are held back
    /// ([`weapon_hold::weapon_hold`]).
    async fn weapon_ready(&mut self, unit: Datum) -> bool
    where
        Self: Sized,
    {
        weapon_hold::weapon_hold(self, unit)
    }
    /// `189210(name, unit, {none, line, fraction, 0})`: starts the idle
    /// pose's line; `name` is the image's immediate at `c5c04`.
    async fn idle_pose_start(&mut self, unit: Datum, line: u32, fraction: f32);
    /// `100430(weapon, flags, value)`; the guest reads the flags as a
    /// word and its upper half is the stack's leftover.
    async fn weapon_flags(&mut self, weapon: Datum, flags: u16, value: f32);
    /// `1c9c80(victim: unit, word, amount, 0, 1)`, with `edx` the source:
    /// the deferred injury notice.
    async fn injury(&mut self, unit: Datum, word: u16, amount: u32, source: Datum);
    /// `100880(weapon, none)`: the held weapon's idle test.
    async fn weapon_test(&mut self, weapon: Datum) -> bool;
    /// `bfe60(team + 0x10, the local player's team record)`: whether the
    /// team is friendly to the player.
    async fn friendly_to_player(&mut self, team: i16) -> bool;
    /// `b58c0(entity, flags)`.
    async fn entity_event(&mut self, entity: u32, flags: u32);
    /// `c5890(state)` with `edi` the unit's body: a unit state change (the
    /// light off or on, the camouflage's end).
    async fn light_state(&mut self, unit: Datum, state: u16);
    /// `c5740(unit, on)`: the camouflage switches.
    async fn camo_set(&mut self, unit: Datum, on: bool);
    /// `20b140(speaker, record, 0)`: makes the line's sound; `record` is
    /// the block's record at body offset `at`.
    async fn dialogue_voice(&mut self, unit: Datum, speaker: Datum, at: usize);
    /// `1891d0(imm, unit, {flags, speaker, 1.0, record})`: starts the line;
    /// the handle. `record` is at body offset `at`, as the voice call's is.
    async fn dialogue_start(&mut self, unit: Datum, flags: u32, speaker: Datum, at: usize) -> u32;
    /// `20d220(sound, unit, line, record)`: begins the sound; `record` is
    /// at body offset `at`.
    async fn dialogue_sound_begin(&mut self, unit: Datum, sound: u32, line: u16, at: usize);
    /// `20d570(sound, unit, record)` with `dx` the line.
    async fn dialogue_sound_step(&mut self, unit: Datum, sound: u32, line: u16, at: usize);
    /// `20fd50(unit, sound)`: ends the sound.
    async fn dialogue_sound_end(&mut self, unit: Datum, sound: u32);
    /// `d0c10(unit)`: the powered seats' first step ([`leaves::control_begin`]).
    async fn control_begin(&mut self, unit: Datum)
    where
        Self: Sized,
    {
        leaves::control_begin(self, unit).await
    }
    /// `e68c0(n, unit)`: sets one unit state.
    async fn state_set(&mut self, unit: Datum, n: u32);
    /// `d1080(unit, frame, gains) -> al`: the unit's control frame, none
    /// when it has none.
    async fn control_frame(&mut self, unit: Datum) -> Option<ControlFrame>
    where
        Self: Sized,
    {
        leaves::control_frame(self, unit).await
    }
    /// `138880() -> al`.
    async fn view_test(&mut self, unit: Datum) -> bool;

    // The movement's reads and callouts. A host that does not answer them
    // stops by name.
    /// The definition's aim and look rates (`+0x144`, `+0x148`, `+0x14c`,
    /// `+0x150`, `+0x154`).
    fn aim_rates(&self, _def: Datum) -> [f32; 5] {
        panic!("unit_update: this host does not answer the aim rates")
    }
    /// The constant vector the frame's position is (`[[0x468788]]`).
    fn vector_88(&self) -> [f32; 3] {
        panic!("unit_update: this host does not answer the frame's constant vector")
    }
    /// The length the clamp's re-based up is compared with (`[0x45dbd8]`).
    fn clamp_threshold(&self) -> f32 {
        panic!("unit_update: this host does not answer the clamp's threshold")
    }
    /// The fraction to byte scale (`[0x45dc38]`).
    fn byte_scale(&self) -> f32 {
        panic!("unit_update: this host does not answer the byte scale")
    }
    /// The image's float `pi` (`[0x5476c4]`) the angle `11ce20` folds a
    /// negative dot with.
    fn pi(&self) -> f32 {
        panic!("unit_update: this host does not answer pi")
    }
    /// The factor the world turn `11f0d0` scales its reach test by
    /// (`[0x45dbf0]`).
    fn turn_factor(&self) -> f32 {
        panic!("unit_update: this host does not answer the turn's factor")
    }
    /// The constant axis the projection `1201a0` answers for a vector
    /// shorter than `small` (`[[0x4687b0]]`).
    fn vector_b0(&self) -> [f32; 3] {
        panic!("unit_update: this host does not answer the projection's axis")
    }
    /// The image's constants of the aim update `c7840` and its callees.
    fn aim_constants(&self) -> AimConstants {
        panic!("unit_update: this host does not answer the aim update's constants")
    }
    /// `bba20(unit)`: wakes the unit for the post walk.
    async fn wake_for_post(&mut self, _unit: Datum) {
        panic!("unit_update: this host does not answer bba20")
    }
}

/// `fld dword; fistp dword` under the guest's rounding (to nearest, ties
/// to even): the integer, or the integer indefinite `i32::MIN` when the
/// value is not finite or does not fit.
pub(crate) fn fistp(x: f32) -> i32 {
    let r = x.round_ties_even();
    if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { i32::MIN } else { r as i32 }
}

/// The live unit `unit` names. Retail indexes the headers by the handle's
/// low half and does not compare the salt; a slot with no object is a
/// named panic, as the table disagrees with the walk that named it.
pub(crate) fn rec<'a>(t: &'a ObjectTable, who: &str, unit: u32) -> &'a ObjectRecord {
    t.at_slot_of(unit)
        .unwrap_or_else(|| panic!("unit_update::{who}: handle {unit:08x} names no live object"))
        .1
}

/// [`rec`], mutable.
pub(crate) fn rec_mut<'a>(t: &'a mut ObjectTable, who: &str, unit: u32) -> &'a mut ObjectRecord {
    let h = t
        .handle_at(unit as u16)
        .unwrap_or_else(|| panic!("unit_update::{who}: handle {unit:08x} names no live object"));
    t.get_mut(h)
        .unwrap_or_else(|| panic!("unit_update::{who}: slot of {unit:08x} has no record"))
}

/// The weapon word of slot `slot` of a unit: retail indexes the four
/// words by the signed byte whatever its value, so a slot outside them
/// reads the words around; one outside the body is a named panic.
pub(crate) fn weapon_in(r: &ObjectRecord, who: &str, unit: Datum, slot: i8) -> Datum {
    let at = (crate::unit_part::BODY_OFFSET + crate::unit_part::UnitPart::WEAPONS.offset as usize) as i64
        + i64::from(slot) * 4;
    let word = usize::try_from(at).ok().and_then(|a| r.body.get(a..a + 4)).unwrap_or_else(|| {
        panic!("unit_update::{who}: weapon slot {slot} of {unit:?} at body{at:+#x} is outside the body")
    });
    Datum(u32::from_le_bytes(word.try_into().expect("four bytes")))
}

/// The use button, the flashlight's toggle bit, of a player's unit: the
/// host's equipment use (docs/games/h3/equipment.md, "The host").
async fn equipment<H: UnitHost>(h: &mut H, unit: Datum) {
    let r = rec(h.table(), "equipment", unit.raw());
    if r.unit_field(crate::UnitPart::PLAYER).is_none() || r.unit_field(crate::UnitPart::CONTROL_FLAGS) & light::TOGGLE == 0 {
        return;
    }
    h.equipment_use(unit).await;
}

/// `c6b30 (unit) -> al`: the unit's update. Every callee runs, whatever an
/// earlier one answered; the answer is the OR of the first five (control,
/// state, movement, powered seats, timers): whether the unit did something
/// the post walk must see. The dialogue, the team, the camouflage and the
/// light answer nothing.
pub async fn update<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let mut did = control(h, unit).await;
    did |= state(h, unit).await;
    did |= movement(h, unit).await;
    did |= seats(h, unit).await;
    did |= timers(h, unit).await;
    if !h.dialogue_guest(unit).await {
        dialogue(h, unit).await;
    }
    team(h, unit);
    camo(h, unit).await;
    // A hooked guest body (Halo 1's scope and flashlight hooks sit on it)
    // runs through its chain, but retail's body returns at once outside the
    // campaign, so only in the campaign does it stand in for the kernel; a
    // multiplayer or sandbox unit keeps the kernel's flashlight.
    let guest_light = h.light_guest(unit).await && h.campaign();
    if !guest_light {
        light(h, unit).await;
    }
    equipment(h, unit).await;
    // Last: a detach deletes the unit's parent and takes it out of its seat.
    detach::detach(h, unit).await;
    did
}
