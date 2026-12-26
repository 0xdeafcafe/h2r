//! Numbers a seed decides, the same on every machine.

/// SplitMix64.
#[derive(Clone, Debug)]
pub(crate) struct Luck(u64);

impl Luck {
    pub fn new(seed: u64) -> Luck {
        Luck(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }

    /// One of `0..count`, 0 when there are none.
    pub fn below(&mut self, count: usize) -> usize {
        (self.next() % count.max(1) as u64) as usize
    }

    /// One of `weights`, by how much each weighs.
    pub fn weighed(&mut self, weights: &[f32]) -> Option<usize> {
        let all: f32 = weights.iter().sum();
        let mut left = (self.next() >> 40) as f32 / (1u64 << 24) as f32 * all;
        let mut last = None;
        for (i, weight) in weights.iter().enumerate() {
            if *weight > 0.0 {
                last = Some(i);
                if left < *weight {
                    break;
                }
                left -= weight;
            }
        }
        last
    }

    /// Up to `count` of a list, no two the same, in the order drawn.
    pub fn some<T>(&mut self, mut list: Vec<T>, count: usize) -> Vec<T> {
        for i in 0..count.min(list.len()) {
            let drawn = i + self.below(list.len() - i);
            list.swap(i, drawn);
        }
        list.truncate(count);
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_always_gives_the_same_and_weightless_ones_are_never_picked() {
        let roll = |seed| {
            let mut luck = Luck::new(seed);
            (0..8).map(|_| luck.below(1000)).collect::<Vec<_>>()
        };
        assert_eq!(roll(7), roll(7));
        assert_ne!(roll(7), roll(8));
        let mut luck = Luck::new(1);
        assert!((0..50).all(|_| luck.weighed(&[0.0, 2.0, 0.0]) == Some(1)));
        assert_eq!(luck.weighed(&[0.0]), None);
        assert_eq!(luck.some((0..9).collect(), 3).len(), 3);
    }
}
