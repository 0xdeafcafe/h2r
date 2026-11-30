//! What a build stage costs: wall time, this process's CPU time and peak
//! resident set, and the CPU time and largest peak of the child processes
//! it has waited for (clang). `h2 build` prints one [`Stage::cost`] per
//! phase and `wasmgen::lift_xbe` records the peak per stage
//! (docs/recompiler/emit/build-cache.md, "Profiles and timing"), so a change to the
//! build is measured by the build itself.
//!
//! Always on: one `getrusage` call per sample, a few microseconds. Peaks
//! are high-water marks, not per-stage figures: a stage's peak is the
//! process's peak so far, so the stage that raises it is the one whose
//! number grows. On wasm32 the peak is the linear memory's size, which
//! never shrinks; there is no CPU clock there. Windows reports nothing
//! (zeros) yet.

/// One reading of the process's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    /// User plus system CPU time of this process, in seconds.
    pub cpu_secs: f64,
    /// User plus system CPU time of every child waited for, in seconds.
    pub child_cpu_secs: f64,
    /// This process's peak resident set so far, in bytes.
    pub peak_bytes: u64,
    /// The largest peak resident set of any child waited for, in bytes.
    pub child_peak_bytes: u64,
}

/// The counters now.
pub fn sample() -> Sample {
    imp::sample()
}

#[cfg(all(unix, target_pointer_width = "64"))]
mod imp {
    use super::Sample;

    /// `struct timeval` on 64-bit macOS (an `int` of microseconds, padded)
    /// and 64-bit Linux (a `long`).
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct TimeVal {
        sec: i64,
        #[cfg(target_vendor = "apple")]
        usec: i32,
        #[cfg(not(target_vendor = "apple"))]
        usec: i64,
    }

    /// `struct rusage`: two timevals, then fourteen `long`s, the first of
    /// which is `ru_maxrss`.
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct RUsage {
        utime: TimeVal,
        stime: TimeVal,
        maxrss: i64,
        rest: [i64; 13],
    }

    const RUSAGE_SELF: i32 = 0;
    const RUSAGE_CHILDREN: i32 = -1;

    /// `ru_maxrss` is in bytes on Apple's systems and in KiB elsewhere.
    const MAXRSS_UNIT: u64 = if cfg!(target_vendor = "apple") { 1 } else { 1024 };

    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut RUsage) -> i32;
    }

    fn read(who: i32) -> Option<RUsage> {
        let mut u = RUsage::default();
        // SAFETY: `u` is a writable `struct rusage` of this target's layout.
        (unsafe { getrusage(who, &mut u) } == 0).then_some(u)
    }

    fn cpu(u: &RUsage) -> f64 {
        let t = |v: &TimeVal| v.sec as f64 + v.usec as f64 / 1e6;
        t(&u.utime) + t(&u.stime)
    }

    pub fn sample() -> Sample {
        let mut s = Sample::default();
        if let Some(u) = read(RUSAGE_SELF) {
            s.cpu_secs = cpu(&u);
            s.peak_bytes = u.maxrss.max(0) as u64 * MAXRSS_UNIT;
        }
        if let Some(u) = read(RUSAGE_CHILDREN) {
            s.child_cpu_secs = cpu(&u);
            s.child_peak_bytes = u.maxrss.max(0) as u64 * MAXRSS_UNIT;
        }
        s
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::Sample;

    pub fn sample() -> Sample {
        Sample { peak_bytes: core::arch::wasm32::memory_size::<0>() as u64 * 65536, ..Default::default() }
    }
}

#[cfg(not(any(all(unix, target_pointer_width = "64"), target_arch = "wasm32")))]
mod imp {
    use super::Sample;

    pub fn sample() -> Sample {
        Sample::default()
    }
}

/// A stage being measured: the clock and the counters at its start.
#[derive(Debug, Clone, Copy)]
pub struct Stage {
    #[cfg(not(target_arch = "wasm32"))]
    wall: timeline::host_clock::Instant,
    at: Sample,
}

impl Stage {
    pub fn start() -> Stage {
        Stage {
            #[cfg(not(target_arch = "wasm32"))]
            wall: timeline::host_clock::Instant::now(),
            at: sample(),
        }
    }

    /// Wall seconds since [`Stage::start`] (0 on wasm32, which has no clock).
    pub fn secs(&self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.wall.elapsed().as_secs_f64();
        #[cfg(target_arch = "wasm32")]
        0.0
    }

    /// What the stage has cost so far: wall seconds, this process's and its
    /// children's CPU seconds since the start, and the peaks now.
    pub fn cost(&self) -> Cost {
        let now = sample();
        Cost {
            wall_secs: self.secs(),
            cpu_secs: (now.cpu_secs - self.at.cpu_secs).max(0.0),
            child_cpu_secs: (now.child_cpu_secs - self.at.child_cpu_secs).max(0.0),
            peak_bytes: now.peak_bytes,
            child_peak_bytes: now.child_peak_bytes,
        }
    }
}

/// A stage's cost ([`Stage::cost`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    pub wall_secs: f64,
    pub cpu_secs: f64,
    pub child_cpu_secs: f64,
    pub peak_bytes: u64,
    pub child_peak_bytes: u64,
}

impl std::fmt::Display for Cost {
    /// `cpu 7.9s, peak 1.42 GB`, with `, clang cpu 610.2s, clang peak
    /// 0.91 GB` when children ran during the stage.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cpu {:.1}s, peak {:.2} GB", self.cpu_secs, self.peak_bytes as f64 / 1e9)?;
        if self.child_cpu_secs > 0.0 {
            write!(
                f,
                ", children cpu {:.1}s, largest child peak {:.2} GB",
                self.child_cpu_secs,
                self.child_peak_bytes as f64 / 1e9
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_grow_and_a_stage_costs_what_it_spent() {
        let st = Stage::start();
        // Touch 64 MiB so the peak cannot be below it.
        let v = vec![1u8; 64 << 20];
        let mut x = 0u64;
        for b in v.iter().step_by(4096) {
            x = x.wrapping_add(*b as u64);
        }
        assert!(x > 0);
        let c = st.cost();
        if cfg!(all(unix, target_pointer_width = "64")) {
            assert!(c.peak_bytes >= 64 << 20, "{c:?}");
            assert!(c.cpu_secs >= 0.0 && c.cpu_secs < 60.0, "{c:?}");
            assert!(sample().peak_bytes >= c.peak_bytes, "peaks only grow");
        }
        let line = c.to_string();
        assert!(line.starts_with("cpu ") && line.contains(" GB"), "{line}");
        // No "children" check: the counters are the process's, and another
        // test in this binary waits for a child.
        drop(v);
    }

    #[test]
    fn a_waited_for_child_shows_in_the_children_counters() {
        if !cfg!(all(unix, target_pointer_width = "64")) {
            return;
        }
        let before = sample();
        let ok = std::process::Command::new("/bin/sh").args(["-c", "i=0; while [ $i -lt 20000 ]; do i=$((i+1)); done"]).status();
        if !ok.is_ok_and(|s| s.success()) {
            return;
        }
        let after = sample();
        assert!(after.child_cpu_secs >= before.child_cpu_secs);
        assert!(after.child_peak_bytes > 0, "{after:?}");
    }
}
