//! What the page passes in place of command-line flags and environment
//! variables. `std::env::var` is always unset on wasm32, so every switch
//! the native runtime reads keeps its default in the browser; the settings
//! the web runtime needs are these, as `key=value` pairs.

/// The web runtime's settings. [`Options::default`] is what an empty
/// string gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// `slices`: scheduler slices one step may run before it returns to
    /// the page with no frame done.
    pub max_slices_per_step: u64,
    /// `frame_hz`: logical frames a second. A step ends when the guest
    /// presents or when logical time reaches the next frame's deadline.
    pub frame_hz: u32,
    /// `preempt`: guest memory accesses per thread slice before generated
    /// code yields (`kernel::Machine::preempt_slice`), or `off`.
    pub preempt_slice: Option<u64>,
    /// `transfers`: runner transfers per slice (`kernel::Machine::max_transfers_per_slice`).
    pub max_transfers_per_slice: u64,
    /// `utility_partition`: the cache partition (3 to 5) the title's Z: is.
    pub utility_partition: u8,
    /// `epoch_100ns`: the NT boot time, for a replay; else the page's wall clock.
    pub epoch_100ns: Option<u64>,
}

/// `runtime::preempt::DEFAULT_SLICE` (a test with the machine pins it).
pub const DEFAULT_PREEMPT_SLICE: u64 = 65_536;

impl Default for Options {
    fn default() -> Self {
        Self {
            max_slices_per_step: 20_000,
            frame_hz: 60,
            preempt_slice: Some(DEFAULT_PREEMPT_SLICE),
            max_transfers_per_slice: 1_000_000,
            utility_partition: 5,
            epoch_100ns: None,
        }
    }
}

fn number(key: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("option {key}: {value:?} is not a whole number"))
}

impl Options {
    /// `key=value` pairs separated by `&`, `;` or whitespace. An unknown
    /// key or a value out of range is an error, not ignored.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut o = Self::default();
        for pair in text.split(['&', ';', ' ', '\t', '\n', '\r']).filter(|p| !p.is_empty()) {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| format!("option {pair:?}: expected key=value"))?;
            match key {
                "slices" => {
                    o.max_slices_per_step = number(key, value)?;
                    if o.max_slices_per_step == 0 {
                        return Err("option slices: at least 1".into());
                    }
                }
                "frame_hz" => {
                    let hz = number(key, value)?;
                    if !(1..=1000).contains(&hz) {
                        return Err(format!("option frame_hz: {hz} is not 1 to 1000"));
                    }
                    o.frame_hz = hz as u32;
                }
                "preempt" => {
                    o.preempt_slice = if value == "off" { None } else { Some(number(key, value)?) };
                }
                "transfers" => o.max_transfers_per_slice = number(key, value)?,
                "utility_partition" => {
                    let p = number(key, value)?;
                    if !(3..=5).contains(&p) {
                        return Err(format!("option utility_partition: {p} is not 3 to 5"));
                    }
                    o.utility_partition = p as u8;
                }
                "epoch_100ns" => o.epoch_100ns = Some(number(key, value)?),
                _ => return Err(format!("unknown option {key:?}")),
            }
        }
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse_from_the_pages_string() {
        assert_eq!(Options::parse("").unwrap(), Options::default());
        let o = Options::parse("slices=500&frame_hz=30; preempt=off\nutility_partition=3 epoch_100ns=7").unwrap();
        assert_eq!(o.max_slices_per_step, 500);
        assert_eq!(o.frame_hz, 30);
        assert_eq!(o.preempt_slice, None);
        assert_eq!(o.utility_partition, 3);
        assert_eq!(o.epoch_100ns, Some(7));
        assert_eq!(Options::parse("preempt=1024").unwrap().preempt_slice, Some(1024));
        for bad in ["slices=0", "frame_hz=0", "utility_partition=2", "speed=11", "slices", "transfers=-1"] {
            assert!(Options::parse(bad).is_err(), "{bad}");
        }
    }
}
