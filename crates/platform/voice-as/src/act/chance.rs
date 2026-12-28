//! Numbers by chance that are the same for the same seed (SplitMix64).
pub(crate) struct Chance(pub u64);
impl Chance {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    /// From 0 up to, but never, 1.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    /// Of the normal distribution (Box and Muller).
    pub fn normal(&mut self, n: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(n + 1);
        while out.len() < n {
            let far = (-2. * (1. - self.unit()).ln()).sqrt();
            let (sin, cos) = (std::f64::consts::TAU * self.unit()).sin_cos();
            out.extend([(far * cos) as f32, (far * sin) as f32]);
        }
        out.truncate(n);
        out
    }
    pub fn shuffle<T>(&mut self, all: &mut [T]) {
        for i in (1..all.len()).rev() {
            all.swap(i, self.below(i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_is_normal_and_the_same_again() {
        let x = Chance(7).normal(20_001);
        assert_eq!(x, Chance(7).normal(20_001));
        let mean = x.iter().sum::<f32>() / 20_001.;
        let wide = x.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / 20_001.;
        assert!(
            mean.abs() < 0.03 && (wide - 1.).abs() < 0.03,
            "{mean} {wide}"
        );
    }
}
