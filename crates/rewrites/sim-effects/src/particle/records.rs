//! The three particle datum layouts, in retail's bytes (docs/rewrites/sim-effects/sim-effects.md,
//! "Particle store, update and stepper"). Each record holds the bytes after the pool's salt word
//! (`+0`, two bytes) and reads and writes them by offset, so a scatter
//! returns the guest exactly what an import read.

use sim_world::{Reader, Record, RestoreError, Writer};

/// "No handle", "no particle".
pub const NONE: u32 = u32::MAX;
/// The pool's salt prefix.
pub const SALT_BYTES: usize = 2;

/// A datum a [`super::table::Slab`] holds: a retail layout of `SIZE` bytes
/// that round-trips whole.
pub trait Image: Record + Clone + Default {
    const SIZE: usize;
    /// The record from a retail element of exactly `SIZE` bytes; the salt
    /// prefix is dropped.
    fn from_retail(bytes: &[u8]) -> Self;
    /// The retail element: `SIZE` bytes with the salt prefix zero.
    fn to_retail(&self) -> Vec<u8>;
}

fn u(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"))
}
fn f(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u(b, at))
}
fn h(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().expect("two bytes"))
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// Bits of a particle's flags word (`+2`).
pub mod flag {
    /// Past its life: the walk gives it the death callback and frees it.
    pub const EXPIRED: u16 = 1;
    /// At rest: asks its tag's rest query each tick.
    pub const INACTIVE: u16 = 8;
    /// Born or moved this tick: the rest test looks at its speed.
    pub const CHECK_SPEED: u16 = 16;
}

/// One particle, `0x40` bytes (`[0x51ec84]`).
#[derive(Clone, Copy, Debug)]
pub struct Particle {
    /// `+2`: [`flag`] bits; the top three bits are the variant drawn at birth.
    pub flags: u16,
    /// `+4`: the next particle of the emitter's list.
    pub next: u32,
    /// `+8`: the age as a fraction of its life; dies past 1.
    pub age: f32,
    /// `+0xc`: the age gained a second, `1 / lifespan`.
    pub rate: f32,
    /// `+0x10`: the system's age (`[system + 4]`, binary32 bits) when the particle was born.
    pub system_age: u32,
    /// `+0x14..+0x1c`: four 16-bit draws made at birth.
    pub random: [u16; 4],
    /// `+0x1c`.
    pub position: [f32; 3],
    /// `+0x28`.
    pub velocity: [f32; 3],
    /// `+0x34`: turns a second.
    pub spin: f32,
    /// `+0x38`: the phase, in turns.
    pub angle: f32,
    /// `+0x3c`: the system's colour word (`[system + 0x50]`).
    pub colour: u32,
}

impl Default for Particle {
    fn default() -> Self {
        Self::from_retail(&[0; 0x40])
    }
}

impl Image for Particle {
    const SIZE: usize = 0x40;

    fn from_retail(b: &[u8]) -> Self {
        assert_eq!(b.len(), Self::SIZE, "a retail particle is 0x40 bytes");
        let v3 = |at| [f(b, at), f(b, at + 4), f(b, at + 8)];
        Self {
            flags: h(b, 2),
            next: u(b, 4),
            age: f(b, 8),
            rate: f(b, 0xc),
            system_age: u(b, 0x10),
            random: [h(b, 0x14), h(b, 0x16), h(b, 0x18), h(b, 0x1a)],
            position: v3(0x1c),
            velocity: v3(0x28),
            spin: f(b, 0x34),
            angle: f(b, 0x38),
            colour: u(b, 0x3c),
        }
    }

    fn to_retail(&self) -> Vec<u8> {
        let mut b = vec![0u8; Self::SIZE];
        put16(&mut b, 2, self.flags);
        put32(&mut b, 4, self.next);
        put32(&mut b, 8, self.age.to_bits());
        put32(&mut b, 0xc, self.rate.to_bits());
        put32(&mut b, 0x10, self.system_age);
        for (i, r) in self.random.iter().enumerate() {
            put16(&mut b, 0x14 + 2 * i, *r);
        }
        for i in 0..3 {
            put32(&mut b, 0x1c + 4 * i, self.position[i].to_bits());
            put32(&mut b, 0x28 + 4 * i, self.velocity[i].to_bits());
        }
        put32(&mut b, 0x34, self.spin.to_bits());
        put32(&mut b, 0x38, self.angle.to_bits());
        put32(&mut b, 0x3c, self.colour);
        b
    }
}

impl Particle {
    /// Whether two particles are the same bytes: NaN-safe, unlike `==`.
    pub fn same(&self, other: &Self) -> bool {
        self.to_retail() == other.to_retail()
    }
}

/// `Record` for a retail layout: the bytes after the salt.
macro_rules! bytes_record {
    ($t:ty) => {
        impl Record for $t {
            fn write(&self, w: &mut Writer) {
                w.bytes(&self.to_retail()[SALT_BYTES..]);
            }
            fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
                let mut full = vec![0u8; <$t as Image>::SIZE];
                full[SALT_BYTES..].copy_from_slice(r.take(<$t as Image>::SIZE - SALT_BYTES)?);
                Ok(<$t as Image>::from_retail(&full))
            }
        }
    };
}
bytes_record!(Particle);

/// One emitter instance, `0x4c` bytes (`[0x51ec88]`): a particle system's
/// emitter, its particle list and its birth accumulator. Only the words the
/// particle phase reads are named; the rest (the input block the property
/// evaluator keeps, `particle_emission`) is the untouched remainder.
#[derive(Clone, Debug)]
pub struct Emitter {
    pub raw: [u8; 0x4c],
}

impl Default for Emitter {
    fn default() -> Self {
        Self { raw: [0; 0x4c] }
    }
}

impl Emitter {
    /// `+4`: the first particle of the list, [`NONE`] for none.
    pub fn first(&self) -> u32 {
        u(&self.raw, 4)
    }
    pub fn set_first(&mut self, v: u32) {
        put32(&mut self.raw, 4, v);
    }
    /// `+8`: the next emitter of the system, [`NONE`] for none.
    pub fn next(&self) -> u32 {
        u(&self.raw, 8)
    }
    pub fn set_next(&mut self, v: u32) {
        put32(&mut self.raw, 8, v);
    }
    /// `+0xc`: the births owed, a whole one a particle.
    pub fn accumulator(&self) -> f32 {
        f(&self.raw, 0xc)
    }
    pub fn set_accumulator(&mut self, v: f32) {
        put32(&mut self.raw, 0xc, v.to_bits());
    }
    /// `+2`: the particles born into it (`inc word [emitter + 2]`).
    pub fn count(&self) -> u16 {
        h(&self.raw, 2)
    }
    pub fn set_count(&mut self, v: u16) {
        put16(&mut self.raw, 2, v);
    }
    /// `+0x10`: the nine words of the orientation the particles are placed
    /// by, as rows.
    pub fn matrix(&self) -> [f32; 9] {
        std::array::from_fn(|i| f(&self.raw, 0x10 + 4 * i))
    }
    pub fn set_matrix(&mut self, m: &[f32; 9]) {
        for (i, v) in m.iter().enumerate() {
            put32(&mut self.raw, 0x10 + 4 * i, v.to_bits());
        }
    }
    /// `+0x34`: where it is; `+0x40` where it was a tick ago.
    pub fn position(&self) -> [f32; 3] {
        std::array::from_fn(|i| f(&self.raw, 0x34 + 4 * i))
    }
    pub fn set_position(&mut self, v: [f32; 3]) {
        for (i, x) in v.iter().enumerate() {
            put32(&mut self.raw, 0x34 + 4 * i, x.to_bits());
        }
    }
    pub fn previous(&self) -> [f32; 3] {
        std::array::from_fn(|i| f(&self.raw, 0x40 + 4 * i))
    }
    pub fn set_previous(&mut self, v: [f32; 3]) {
        for (i, x) in v.iter().enumerate() {
            put32(&mut self.raw, 0x40 + 4 * i, x.to_bits());
        }
    }
}

impl Image for Emitter {
    const SIZE: usize = 0x4c;
    fn from_retail(b: &[u8]) -> Self {
        assert_eq!(b.len(), Self::SIZE, "a retail emitter is 0x4c bytes");
        let mut raw = [0u8; 0x4c];
        raw[SALT_BYTES..].copy_from_slice(&b[SALT_BYTES..]);
        Self { raw }
    }
    fn to_retail(&self) -> Vec<u8> {
        self.raw.to_vec()
    }
}
bytes_record!(Emitter);

/// One particle system, `0x54` bytes (`[0x510c74]`).
#[derive(Clone, Debug)]
pub struct System {
    pub raw: [u8; 0x54],
}

impl Default for System {
    fn default() -> Self {
        Self { raw: [0; 0x54] }
    }
}

/// Bits of a system's flags word (`+0xc`).
pub mod system_flag {
    /// With [`WRAP`], a particle past its life wraps instead of expiring.
    pub const LOOPS: u16 = 1;
    /// Active: the particle phase updates its particles. Cleared when the
    /// system's emitter ends.
    pub const ACTIVE: u16 = 1 << 3;
    pub const WRAP: u16 = 1 << 6;
}

impl System {
    /// `+0xc`: [`system_flag`] bits.
    pub fn flags(&self) -> u16 {
        h(&self.raw, 0xc)
    }
    pub fn set_flags(&mut self, v: u16) {
        put16(&mut self.raw, 0xc, v);
    }
    /// `+0x10`: the effect tag the system belongs to.
    pub fn tag(&self) -> u32 {
        u(&self.raw, 0x10)
    }
    pub fn set_tag(&mut self, v: u32) {
        put32(&mut self.raw, 0x10, v);
    }
    /// The word at `off`.
    pub fn word(&self, off: usize) -> u32 {
        u(&self.raw, off)
    }
    pub fn set_word(&mut self, off: usize, v: u32) {
        put32(&mut self.raw, off, v);
    }
    /// `+4`: the system's age; `+8` the age gained a second.
    pub fn age(&self) -> f32 {
        f(&self.raw, 4)
    }
    pub fn set_age(&mut self, v: f32) {
        put32(&mut self.raw, 4, v.to_bits());
    }
    pub fn rate(&self) -> f32 {
        f(&self.raw, 8)
    }
    pub fn set_rate(&mut self, v: f32) {
        put32(&mut self.raw, 8, v.to_bits());
    }
    /// `+0x18`: the effect handle the system belongs to, [`NONE`] for none.
    pub fn owner(&self) -> u32 {
        u(&self.raw, 0x18)
    }
    pub fn set_owner(&mut self, v: u32) {
        put32(&mut self.raw, 0x18, v);
    }
    /// `+0x50`: the colour word the particles take.
    pub fn colour(&self) -> u32 {
        u(&self.raw, 0x50)
    }
    pub fn set_colour(&mut self, v: u32) {
        put32(&mut self.raw, 0x50, v);
    }
}

impl Image for System {
    const SIZE: usize = 0x54;
    fn from_retail(b: &[u8]) -> Self {
        assert_eq!(b.len(), Self::SIZE, "a retail system is 0x54 bytes");
        let mut raw = [0u8; 0x54];
        raw[SALT_BYTES..].copy_from_slice(&b[SALT_BYTES..]);
        Self { raw }
    }
    fn to_retail(&self) -> Vec<u8> {
        self.raw.to_vec()
    }
}
bytes_record!(System);

/// One particle location, `0x34` bytes (`[0x51ec8c]`): where a system emits
/// from, made by `0x248620` and linked into the system's list by
/// `0x248d90`. `+4` the first emitter, `+8` the last, `+0xc` the next
/// location, `+0x10` and `+0x20` positions, `+0x1c` the emission (faded by
/// `0x248970`), `+0x2c` and `+0x30` words, `+3` a colour byte.
#[derive(Clone, Debug)]
pub struct LocationRecord {
    pub raw: [u8; 0x34],
}

impl Default for LocationRecord {
    fn default() -> Self {
        Self { raw: [0; 0x34] }
    }
}

impl LocationRecord {
    pub fn word(&self, off: usize) -> u32 {
        u(&self.raw, off)
    }
    pub fn set_word(&mut self, off: usize, v: u32) {
        put32(&mut self.raw, off, v);
    }
    /// `+4`: the first emitter, [`NONE`] for none.
    pub fn first(&self) -> u32 {
        self.word(4)
    }
    /// `+8`: the last emitter.
    pub fn last(&self) -> u32 {
        self.word(8)
    }
    /// `+0xc`: the next location of the system.
    pub fn next(&self) -> u32 {
        self.word(0xc)
    }
    /// `+0x1c`: the emission.
    pub fn emission(&self) -> f32 {
        f(&self.raw, 0x1c)
    }
    pub fn set_emission(&mut self, v: f32) {
        put32(&mut self.raw, 0x1c, v.to_bits());
    }
    pub fn set_first(&mut self, v: u32) {
        self.set_word(4, v);
    }
    pub fn set_last(&mut self, v: u32) {
        self.set_word(8, v);
    }
    pub fn set_next(&mut self, v: u32) {
        self.set_word(0xc, v);
    }
    /// `+3`: the colour byte, drawn at creation.
    pub fn byte3(&self) -> u8 {
        self.raw[3]
    }
    /// `+2`: the byte the fade's caller stores (non-zero: full emission).
    pub fn byte2(&self) -> u8 {
        self.raw[2]
    }
    /// `+0x10`: where the location is (the place's position).
    pub fn position(&self) -> [f32; 3] {
        [f(&self.raw, 0x10), f(&self.raw, 0x14), f(&self.raw, 0x18)]
    }
    pub fn set_position(&mut self, v: [f32; 3]) {
        for (i, c) in v.iter().enumerate() {
            put32(&mut self.raw, 0x10 + 4 * i, c.to_bits());
        }
    }
}

impl Image for LocationRecord {
    const SIZE: usize = 0x34;
    fn from_retail(b: &[u8]) -> Self {
        assert_eq!(b.len(), Self::SIZE, "a retail location is 0x34 bytes");
        let mut raw = [0u8; 0x34];
        raw[SALT_BYTES..].copy_from_slice(&b[SALT_BYTES..]);
        Self { raw }
    }
    fn to_retail(&self) -> Vec<u8> {
        self.raw.to_vec()
    }
}
bytes_record!(LocationRecord);
