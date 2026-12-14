//! The level's light under points the game asks about
//! (docs/engine/native-render/objects/native-objects-programs.md, "Terrain
//! patches"): ground the game draws itself (a live terrain patch) is lit
//! by the lightmap texel of the level's own surface under it, as an
//! object is by the texel under its centre.
//!
//! The game asks ([`ask`]) with world points; the frame's object light
//! pass, which has the guest, the lightmap store and entry J, takes a few
//! a frame ([`take`]), samples each ([`crate::sim_lightmap::object::point`])
//! and answers ([`answer`]); the game drains the answers ([`answers`]).
//! Not retail, and nothing here is guest state.

use std::sync::Mutex;

/// What the lightmap sample `0x000d1e10` gives for the level's surface
/// under a point: the output's vector and its two packed colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundSample {
    /// The surface's normal at the hit (output `+0`).
    pub normal: [f32; 3],
    /// The surface's shader's base map at the hit (output `+0xc`), 0..1.
    pub albedo: [f32; 3],
    /// The lightmap page's texel at the hit (output `+0x10`), 0..1 in the
    /// page's units: the level's pass draws its surface times this, times
    /// two.
    pub light: [f32; 3],
}

impl GroundSample {
    /// The sample of the sampler's five output words.
    pub fn of_words(w: [u32; 5]) -> Self {
        Self {
            normal: [f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2])],
            albedo: unpack(w[3]),
            light: unpack(w[4]),
        }
    }
}

/// A packed colour's red, green and blue over 255 (`0x00131bb0`: red in
/// bits 16 to 23).
pub fn unpack(colour: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((colour >> shift) & 0xff) as f32 / 255.0)
}

/// Points waiting at once; more are not taken until some are sampled.
pub const MAX_ASKED: usize = 2048;

static ASKED: Mutex<Vec<[f32; 3]>> = Mutex::new(Vec::new());
static ANSWERED: Mutex<Vec<([f32; 3], Option<GroundSample>)>> = Mutex::new(Vec::new());

fn same(a: [f32; 3], b: [f32; 3]) -> bool {
    a.map(f32::to_bits) == b.map(f32::to_bits)
}

/// Asks for the light under each of `points` not already waiting. Returns
/// how many were added (the rest waited already, or the queue is full).
pub fn ask(points: &[[f32; 3]]) -> usize {
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let mut added = 0;
    for &p in points {
        if asked.len() >= MAX_ASKED {
            break;
        }
        if p.iter().all(|v| v.is_finite()) && !asked.iter().any(|q| same(*q, p)) {
            asked.push(p);
            added += 1;
        }
    }
    added
}

/// Whether any point waits.
pub fn pending() -> bool {
    !ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// The oldest `max` waiting points, taken off the queue: the sampler's.
pub fn take(max: usize) -> Vec<[f32; 3]> {
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let n = max.min(asked.len());
    asked.drain(..n).collect()
}

/// The sampler's answer for `point`: `None` where no ray reached a lit
/// surface of the level.
pub fn answer(point: [f32; 3], sample: Option<GroundSample>) {
    ANSWERED.lock().unwrap_or_else(|e| e.into_inner()).push((point, sample));
}

/// Every answer since the last call, in the order given: the asker's.
pub fn answers() -> Vec<([f32; 3], Option<GroundSample>)> {
    std::mem::take(&mut *ANSWERED.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_colour_unpacks_red_first() {
        assert_eq!(unpack(0xff6b_5244), [0x6b as f32 / 255.0, 0x52 as f32 / 255.0, 0x44 as f32 / 255.0]);
        let s = GroundSample::of_words([0.0f32.to_bits(), 0.0f32.to_bits(), 1.0f32.to_bits(), 0x00ff_0000, 0x0000_00ff]);
        assert_eq!(s.normal, [0.0, 0.0, 1.0]);
        assert_eq!(s.albedo, [1.0, 0.0, 0.0]);
        assert_eq!(s.light, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn points_are_asked_once_taken_in_order_and_answered_once() {
        // The one test that owns the queues.
        let _ = take(usize::MAX);
        let _ = answers();
        assert!(!pending());
        assert_eq!(ask(&[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [1.0, 2.0, 3.0], [f32::NAN, 0.0, 0.0]]), 2);
        assert_eq!(ask(&[[4.0, 5.0, 6.0]]), 0, "a waiting point is not asked twice");
        assert!(pending());
        assert_eq!(take(1), [[1.0, 2.0, 3.0]]);
        assert_eq!(take(8), [[4.0, 5.0, 6.0]]);
        assert!(!pending());
        let s = GroundSample { normal: [0.0, 0.0, 1.0], albedo: [0.5; 3], light: [0.25; 3] };
        answer([1.0, 2.0, 3.0], Some(s));
        answer([4.0, 5.0, 6.0], None);
        assert_eq!(answers(), [([1.0, 2.0, 3.0], Some(s)), ([4.0, 5.0, 6.0], None)]);
        assert!(answers().is_empty());
    }
}
