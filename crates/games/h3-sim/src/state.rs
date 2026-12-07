//! The state a Halo 3 biped carries from tick to tick
//! (docs/games/h3/bipeds.md, "Saves, networking and determinism"), and
//! its fixed little-endian layout in the world's `H3` section.

use sim_world::{Reader, RestoreError, Writer};

/// The motor's mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Ground,
    Airborne,
    Dead,
}

impl Mode {
    fn byte(self) -> u8 {
        match self {
            Mode::Ground => 0,
            Mode::Airborne => 1,
            Mode::Dead => 2,
        }
    }

    fn from_byte(b: u8) -> Option<Mode> {
        Some(match b {
            0 => Mode::Ground,
            1 => Mode::Airborne,
            2 => Mode::Dead,
            _ => return None,
        })
    }
}

/// The class of the landing the biped is in (the motor's halfword `+0x20`:
/// none is `0xffff`, soft 0, hard 1; `0x82385230`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LandingKind {
    #[default]
    None,
    Soft,
    Hard,
}

impl LandingKind {
    fn byte(self) -> u8 {
        match self {
            LandingKind::None => 0,
            LandingKind::Soft => 1,
            LandingKind::Hard => 2,
        }
    }

    fn from_byte(b: u8) -> Option<LandingKind> {
        Some(match b {
            0 => LandingKind::None,
            1 => LandingKind::Soft,
            2 => LandingKind::Hard,
            _ => return None,
        })
    }
}

/// Where the shields are in their stun and recharge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shields {
    #[default]
    Full,
    Stunned,
    Recharging,
}

impl Shields {
    fn byte(self) -> u8 {
        match self {
            Shields::Full => 0,
            Shields::Stunned => 1,
            Shields::Recharging => 2,
        }
    }

    fn from_byte(b: u8) -> Option<Shields> {
        Some(match b {
            0 => Shields::Full,
            1 => Shields::Stunned,
            2 => Shields::Recharging,
            _ => return None,
        })
    }
}

/// One Halo 3 biped's state. A new biped stands on the ground with full
/// shields ([`H3Object::standing`]); a save without the section starts
/// every biped so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct H3Object {
    /// The object's salted handle.
    pub handle: u32,
    pub mode: Mode,
    /// Whether the pills touch the ground.
    pub grounded: bool,
    pub crouching: bool,
    pub airborne_ticks: u16,
    pub landing_ticks: u16,
    pub crouch_ticks: u16,
    pub lunge_ticks: u16,
    /// The `biped_stun` task's count (`object +0x492`, a byte): set by
    /// [`crate::stun::start`], down one a tick, and its share of the stun
    /// duration damps the ground change ([`crate::stun::damping`]).
    pub stun_ticks: u16,
    pub recharge_ticks: u16,
    pub shields: Shields,
    /// The class of the landing in `landing_ticks`.
    pub landing_kind: LandingKind,
    /// The ticks since the last jump launch (the motor's byte `+0x1e`),
    /// counted up to 127 by the jump gate ([`crate::air::jump_gate`]).
    pub since_jump: u16,
    /// The ticks the ground mode has had no ground contact (the motor's
    /// byte `+0x1d`), counted up to 127 ([`crate::air::count`]) and read by
    /// [`crate::air::leaves_ground`].
    pub no_ground_ticks: u16,
    /// A player's hit stun term (`object +0x390`, 0 to 1) as its bits: the
    /// speed scale and the jump penalty read it ([`crate::stun::hit`],
    /// [`crate::stun::decay`]).
    pub stun_term_bits: u32,
    /// The ticks that term holds (`object +0x394`, a signed halfword).
    pub hit_stun_ticks: i16,
    /// The globals' stun movement penalty (`player_information +0x34`) as
    /// its bits, kept from the last hit that read it: the speed scale's
    /// factor (`1 - term x penalty`). 0 until a hit has read it.
    pub stun_penalty_bits: u32,
    /// The ground carry cap's kept anchor (the motor's vector at `+0x10`: the
    /// animation velocity, `in +0x154`, as bits), the tick it was kept on and
    /// whether one is kept ([`crate::ground::carry_cap`]).
    pub carry_anchor_bits: [u32; 3],
    pub carry_tick: u32,
    pub carry_kept: bool,
    /// A player's jump cooldown in ticks (the object's byte `+0x491`): set
    /// by a launch, down one a tick, read by the jump gate.
    pub jump_cooldown: u8,
}

impl H3Object {
    /// The player's hit stun term.
    pub fn stun_term(&self) -> f32 {
        f32::from_bits(self.stun_term_bits)
    }

    pub fn set_stun_term(&mut self, term: f32) {
        self.stun_term_bits = term.to_bits();
    }

    /// A biped standing, on the ground, with full shields.
    pub fn standing(handle: u32) -> Self {
        H3Object { handle, grounded: true, since_jump: crate::air::COUNT_MAX, ..Self::default() }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u8(self.mode.byte());
        w.u8(u8::from(self.grounded));
        w.u8(u8::from(self.crouching));
        w.u8(self.shields.byte());
        for t in [
            self.airborne_ticks,
            self.landing_ticks,
            self.crouch_ticks,
            self.lunge_ticks,
            self.stun_ticks,
            self.recharge_ticks,
        ] {
            w.u16(t);
        }
        w.u8(self.landing_kind.byte());
        w.u16(self.since_jump);
        w.u16(self.no_ground_ticks);
        w.u32(self.stun_term_bits);
        w.u16(self.hit_stun_ticks as u16);
        w.u32(self.stun_penalty_bits);
        for b in self.carry_anchor_bits {
            w.u32(b);
        }
        w.u32(self.carry_tick);
        w.u8(u8::from(self.carry_kept));
        w.u8(self.jump_cooldown);
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let corrupt = |what| RestoreError::Corrupt { kind: crate::store::KIND, what };
        let handle = r.u32()?;
        let mode = Mode::from_byte(r.u8()?).ok_or_else(|| corrupt("a mode of none"))?;
        let flag = |b: u8| match b {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(corrupt("a flag that is not 0 or 1")),
        };
        let grounded = flag(r.u8()?)?;
        let crouching = flag(r.u8()?)?;
        let shields = Shields::from_byte(r.u8()?).ok_or_else(|| corrupt("a shield state of none"))?;
        let mut t = [0u16; 6];
        for v in &mut t {
            *v = r.u16()?;
        }
        let landing_kind = LandingKind::from_byte(r.u8()?).ok_or_else(|| corrupt("a landing kind of none"))?;
        let since_jump = r.u16()?;
        let no_ground_ticks = r.u16()?;
        let stun_term_bits = r.u32()?;
        let hit_stun_ticks = r.u16()? as i16;
        let stun_penalty_bits = r.u32()?;
        let carry_anchor_bits = [r.u32()?, r.u32()?, r.u32()?];
        let carry_tick = r.u32()?;
        let carry_kept = flag(r.u8()?)?;
        let jump_cooldown = r.u8()?;
        Ok(H3Object {
            handle,
            mode,
            grounded,
            crouching,
            airborne_ticks: t[0],
            landing_ticks: t[1],
            crouch_ticks: t[2],
            lunge_ticks: t[3],
            stun_ticks: t[4],
            recharge_ticks: t[5],
            shields,
            landing_kind,
            since_jump,
            no_ground_ticks,
            stun_term_bits,
            hit_stun_ticks,
            stun_penalty_bits,
            carry_anchor_bits,
            carry_tick,
            carry_kept,
            jump_cooldown,
        })
    }
}
