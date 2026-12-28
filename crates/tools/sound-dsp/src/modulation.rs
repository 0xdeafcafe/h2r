use std::f64::consts::TAU;

#[derive(Clone)]
pub struct Motion {
    phase: f64,
    step: f64,
}

impl Motion {
    pub fn new(hz: f64, rate: u32) -> Self {
        Self {
            phase: 0.0,
            step: TAU * hz / f64::from(rate),
        }
    }

    fn position(&mut self, at: u64) {
        self.phase = (self.step * at as f64) % TAU;
    }

    fn advance(&mut self) -> f64 {
        let phase = self.phase;
        self.phase = (phase + self.step) % TAU;
        phase
    }
}

#[derive(Clone)]
pub struct Tremolo {
    motion: Motion,
    depth: f64,
}

impl Tremolo {
    pub fn new(hz: f64, depth: f64, rate: u32) -> Self {
        Self {
            motion: Motion::new(hz, rate),
            depth,
        }
    }

    pub fn position(&mut self, at: u64) {
        self.motion.position(at);
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let gain = 1.0 - (1.0 - self.motion.advance().cos()) * 0.5 * self.depth;
        frame.map(|x| x * gain as f32)
    }
}

/// A fractional modulated delay used for chorus and flanger.
#[derive(Clone)]
pub struct Delay {
    motion: Motion,
    buffer: Vec<[f32; 2]>,
    head: usize,
    centre: f64,
    excursion: f64,
    feedback: f64,
    mix: f64,
    spread: f64,
}

impl Delay {
    pub fn new(hz: f64, depth: f64, mix: f64, feedback: f64, chorus: bool, rate: u32) -> Self {
        let samples = |ms| ms * f64::from(rate) / 1000.0;
        let (base, range, spread) = if chorus {
            (22.0, 12.0, 1.7)
        } else {
            (4.0, 3.8, 0.0)
        };
        let centre: f64 = samples(base);
        let excursion: f64 = samples(range) * depth;
        Self {
            motion: Motion::new(hz, rate),
            buffer: vec![[0.0; 2]; (centre + excursion).ceil() as usize + 3],
            head: 0,
            centre,
            excursion,
            feedback,
            mix,
            spread,
        }
    }

    pub fn position(&mut self, at: u64) {
        self.motion.position(at);
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let phase = self.motion.advance();
        let len = self.buffer.len();
        let mut wet = [0.0; 2];
        for (side, value) in wet.iter_mut().enumerate() {
            let delay =
                (self.centre + self.excursion * (phase + side as f64 * self.spread).sin()).max(1.0);
            let first = (self.head + len - delay as usize) % len;
            let older = (first + len - 1) % len;
            let a = f64::from(self.buffer[first][side]);
            let b = f64::from(self.buffer[older][side]);
            let sample = a + (b - a) * delay.fract();
            *value = sample;
            self.buffer[self.head][side] = (f64::from(frame[side]) + self.feedback * sample) as f32;
        }
        self.head = (self.head + 1) % len;
        std::array::from_fn(|side| {
            (f64::from(frame[side]) * (1.0 - self.mix) + wet[side] * self.mix) as f32
        })
    }
}

#[derive(Clone, Copy)]
pub enum SweepKind {
    Phaser,
    Wah,
}

/// A filter swept up and down by a low-frequency oscillator.
#[derive(Clone)]
pub struct Sweep {
    motion: Motion,
    kind: SweepKind,
    depth: f64,
    mix: f64,
    rate: f64,
    state: [[f64; 4]; 2],
}

impl Sweep {
    pub fn new(kind: SweepKind, hz: f64, depth: f64, mix: f64, rate: u32) -> Self {
        Self {
            motion: Motion::new(hz, rate),
            kind,
            depth,
            mix,
            rate: f64::from(rate),
            state: [[0.0; 4]; 2],
        }
    }

    pub fn position(&mut self, at: u64) {
        self.motion.position(at);
    }

    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let phase = self.motion.advance();
        let hz = (450.0 * 2.0_f64.powf(3.0 * self.depth * phase.sin())).min(self.rate * 0.18);
        let g = (TAU * hz / (2.0 * self.rate)).tan();
        let wet: [f64; 2] = match self.kind {
            SweepKind::Phaser => {
                let a = (g - 1.0) / (g + 1.0);
                std::array::from_fn(|side| {
                    let mut y = f64::from(frame[side]);
                    for z in &mut self.state[side] {
                        let next = a * y + *z;
                        *z = y - a * next;
                        y = next;
                    }
                    y
                })
            }
            SweepKind::Wah => {
                let damping = 0.32;
                let norm = (1.0 + g * (g + damping)).recip();
                std::array::from_fn(|side| {
                    let [s1, s2, ..] = &mut self.state[side];
                    let input = f64::from(frame[side]);
                    let v1 = norm * (*s1 + g * (input - *s2));
                    let v2 = *s2 + g * v1;
                    *s1 = 2.0 * v1 - *s1;
                    *s2 = 2.0 * v2 - *s2;
                    v1 * damping
                })
            }
        };
        std::array::from_fn(|side| {
            (f64::from(frame[side]) * (1.0 - self.mix) + wet[side] * self.mix) as f32
        })
    }
}
