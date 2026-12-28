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
    /// `transfer_yields`: how many times in a row a slice that spends its
    /// `transfers` hands the page its thread back and resumes at the next
    /// step, before the machine stops on `TransferLimit`
    /// (`kernel::Machine::transfer_yields`), or `off` to stop at once.
    pub transfer_yields: Option<u64>,
    /// `utility_partition`: the cache partition (3 to 5) the title's Z: is.
    pub utility_partition: u8,
    /// `epoch_100ns`: the NT boot time, for a replay; else the page's wall clock.
    pub epoch_100ns: Option<u64>,
    /// `live`, `live_accounts`, `live_seed`: the Live server the game
    /// signs in to and as whom; none keeps it offline.
    pub live: Option<Live>,
    /// `agent`: `1` puts the agent API in the plan, its connections relayed
    /// by the page (docs/extensions/agent/agent-api.md, "The browser
    /// game"); the page gives it only on localhost with the dev server's
    /// relay answering. `0`, the default, leaves it out.
    pub agent: bool,
    /// `level`: an installed level's qualified name, e.g. `halo1/a10`.
    /// Omit to start at the menu.
    pub level: Option<String>,
    /// `play` and its companions: the level Studio starts at once.
    pub play: Option<Play>,
    /// `pace`: `on` (the default) holds logical time to wall time, so the
    /// page steps only when a step is due (`WebMachine::due`); `off` steps
    /// at every animation frame, as fast as the display runs, for a
    /// benchmark.
    pub pace: bool,
    /// `fastmem`: `on` (the default) lets lifted handlers make a guest
    /// access in place where the runtime's page table allows it
    /// (docs/recompiler/wasmgen/wasm-tier.md, "Guest memory"); `off` sends
    /// every access through `h2abi_v1_read`/`write`, for bisecting a
    /// divergence or comparing a profile.
    pub fast_memory: bool,
}

/// A level started at once with no menu and no loading screen (`crate::play`,
/// docs/apps/web-runtime/web-runtime.md, "A level Studio hands over").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Play {
    /// `play`: the map file's stem (`lockout`, `03a_oldmombasa`). The map is
    /// the disc's, or the file `h2rt_play_map` named.
    pub stem: String,
    /// `variant`: a stock game type's name (slayer, king, ctf); Slayer when
    /// left out.
    pub variant: Option<String>,
    /// `time_limit`: the round's time limit in seconds, 0 for none.
    pub time_limit: Option<u32>,
    /// `score`: the score to win, 0 for none.
    pub score: Option<u32>,
    /// `difficulty`: a campaign level's (easy, normal, heroic, legendary).
    pub difficulty: Option<String>,
    /// `hold`: `1` leaves the simulation at rest once the level is loaded:
    /// it draws and nothing moves until `sim.mount`.
    pub hold: bool,
    /// `bots`: how many bots play the round, 1 to 15. The level is then hosted
    /// as a System Link lobby on the page's own in-memory sockets, which they
    /// join, as `h2 play --editor --bots` does.
    pub bots: Option<u8>,
    /// `skill`: how well they play (easy, normal, heroic, legendary, mixed).
    pub skill: Option<String>,
    /// `live_seed`, where it is the bots' lobby that needs one: XNet's keys
    /// and nonces are drawn from it.
    pub seed: Option<[u8; 32]>,
    /// `forge`: `1` starts the level in Forge (`crate::forge::start`).
    pub forge: bool,
}

/// The game's Live, from the page (docs/apps/h2-web/web-play.md, "Xbox Live").
#[derive(Clone, PartialEq, Eq)]
pub struct Live {
    /// `live`: the server's base URL (`http` or `https`), the page's origin.
    pub server: String,
    /// `live_accounts`: the accounts file (`web/src/state/account.ts`,
    /// `accountsFile`), in hex; empty for none.
    pub accounts: Vec<u8>,
    /// `live_seed`: 32 random bytes in hex, for XNet's keys and nonces.
    pub seed: [u8; 32],
}

/// The accounts hold private keys: shown by length only.
impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("server", &self.server)
            .field("accounts", &format_args!("{} bytes", self.accounts.len()))
            .finish_non_exhaustive()
    }
}

/// `transfer_yields`' default: with the default `transfers`, a thread runs
/// 50 million transfers without ending its slice before the machine stops,
/// the budget `h2 run` gives a slice.
pub const DEFAULT_TRANSFER_YIELDS: u64 = 49;

/// `runtime::preempt::DEFAULT_SLICE` (a test with the machine pins it).
pub const DEFAULT_PREEMPT_SLICE: u64 = 65_536;

impl Default for Options {
    fn default() -> Self {
        Self {
            max_slices_per_step: 20_000,
            frame_hz: 60,
            preempt_slice: Some(DEFAULT_PREEMPT_SLICE),
            max_transfers_per_slice: 1_000_000,
            transfer_yields: Some(DEFAULT_TRANSFER_YIELDS),
            utility_partition: 5,
            epoch_100ns: None,
            live: None,
            agent: false,
            level: None,
            play: None,
            pace: true,
            fast_memory: true,
        }
    }
}

fn hex(key: &str, value: &str) -> Result<Vec<u8>, String> {
    let bad = || format!("option {key}: not hex");
    if value.len() % 2 != 0 {
        return Err(bad());
    }
    (0..value.len())
        .step_by(2)
        .map(|i| value.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok()).ok_or_else(bad))
        .collect()
}

fn number(key: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("option {key}: {value:?} is not a whole number"))
}

fn small(key: &str, value: &str) -> Result<u32, String> {
    u32::try_from(number(key, value)?).map_err(|_| format!("option {key}: {value:?} is too large"))
}

impl Options {
    /// `key=value` pairs separated by `&`, `;` or whitespace. An unknown
    /// key or a value out of range is an error, not ignored.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut o = Self::default();
        let (mut server, mut accounts, mut seed) = (None, Vec::new(), None::<[u8; 32]>);
        let (mut play, mut stem) = (Play::default(), None);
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
                "transfer_yields" => {
                    o.transfer_yields = if value == "off" { None } else { Some(number(key, value)?) };
                }
                "utility_partition" => {
                    let p = number(key, value)?;
                    if !(3..=5).contains(&p) {
                        return Err(format!("option utility_partition: {p} is not 3 to 5"));
                    }
                    o.utility_partition = p as u8;
                }
                "epoch_100ns" => o.epoch_100ns = Some(number(key, value)?),
                "level" => {
                    if !value.split_once('/').is_some_and(|(game, map)| {
                        !game.is_empty() && !map.is_empty() && !map.contains(['/', '\\'])
                    }) {
                        return Err("option level: expected game/map".into());
                    }
                    o.level = Some(value.to_owned());
                }
                "play" => {
                    if value.is_empty() || value.contains(['/', '\\', ':', '.']) {
                        return Err(format!("option play: {value:?} is not a map file's name without its folder or ending"));
                    }
                    stem = Some(value.to_owned());
                }
                "variant" => play.variant = Some(value.to_owned()),
                "difficulty" => play.difficulty = Some(value.to_owned()),
                "time_limit" => play.time_limit = Some(small(key, value)?),
                "score" => play.score = Some(small(key, value)?),
                "bots" => {
                    let count = number(key, value)?;
                    if !(1..=15).contains(&count) {
                        return Err(format!("option bots: {count} is not 1 to 15"));
                    }
                    play.bots = Some(count as u8);
                }
                "skill" => play.skill = Some(value.to_owned()),
                "hold" => {
                    play.hold = match value {
                        "1" => true,
                        "0" => false,
                        _ => return Err(format!("option hold: {value:?} is not 0 or 1")),
                    };
                }
                "forge" => {
                    play.forge = match value {
                        "1" => true,
                        "0" => false,
                        _ => return Err(format!("option forge: {value:?} is not 0 or 1")),
                    };
                }
                "agent" => {
                    o.agent = match value {
                        "1" => true,
                        "0" => false,
                        _ => return Err(format!("option agent: {value:?} is not 0 or 1")),
                    };
                }
                "pace" => {
                    o.pace = match value {
                        "on" => true,
                        "off" => false,
                        _ => return Err(format!("option pace: {value:?} is not on or off")),
                    };
                }
                "fastmem" => {
                    o.fast_memory = match value {
                        "on" => true,
                        "off" => false,
                        _ => return Err(format!("option fastmem: {value:?} is not on or off")),
                    };
                }
                "live" => {
                    if !(value.starts_with("https://") || value.starts_with("http://")) {
                        return Err(format!("option live: {value:?} is not an http or https URL"));
                    }
                    server = Some(value.trim_end_matches('/').to_owned());
                }
                "live_accounts" => accounts = hex(key, value)?,
                "live_seed" => {
                    let bytes = hex(key, value)?;
                    seed = Some(<[u8; 32]>::try_from(bytes).map_err(|_| "option live_seed: not 32 bytes".to_owned())?);
                }
                _ => return Err(format!("unknown option {key:?}")),
            }
        }
        o.play = match stem {
            Some(stem) => Some(Play { stem, ..play }),
            None if play != Play::default() => return Err("options variant, difficulty, time_limit, score, hold, forge, bots and skill: need play".into()),
            None => None,
        };
        if o.play.as_ref().is_some_and(|play| play.bots.is_some() && play.hold) {
            return Err("options bots and hold: a lobby cannot wait at rest".into());
        }
        if o.play.as_ref().is_some_and(|play| play.bots.is_none() && play.skill.is_some()) {
            return Err("option skill: needs bots".into());
        }
        if o.play.is_some() && o.level.is_some() {
            return Err("options play and level: one level at a time".into());
        }
        if let Some(play) = o.play.as_mut().filter(|play| play.bots.is_some()) {
            if server.is_some() {
                return Err("options bots and live: a lobby of bots is this page's own".into());
            }
            play.seed = Some(seed.take().ok_or("option bots: needs live_seed")?);
        }
        o.live = match (server, seed) {
            (Some(server), Some(seed)) => Some(Live { server, accounts, seed }),
            (None, _) if accounts.is_empty() => None,
            (None, _) => return Err("option live_accounts: needs live".into()),
            (Some(_), None) => return Err("option live: needs live_seed".into()),
        };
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
        assert_eq!(Options::default().transfer_yields, Some(DEFAULT_TRANSFER_YIELDS));
        assert_eq!(Options::parse("transfer_yields=off").unwrap().transfer_yields, None);
        assert_eq!(Options::parse("transfer_yields=3").unwrap().transfer_yields, Some(3));
        assert_eq!(Options::parse("level=halo1/a10").unwrap().level.as_deref(), Some("halo1/a10"));
        for bad in ["level=a10", "level=/a10", "level=halo1/", "level=halo1/../a10"] {
            assert!(Options::parse(bad).is_err(), "{bad}");
        }
        assert!(Options::parse("play=lockout&forge=1").unwrap().play.unwrap().forge);
        assert!(!Options::parse("play=lockout").unwrap().play.unwrap().forge);
        assert!(Options::parse("forge=1").is_err(), "Forge starts on a level");
        assert!(Options::parse("agent=1").unwrap().agent);
        assert!(!Options::parse("agent=0").unwrap().agent);
        assert!(Options::default().pace);
        assert!(!Options::parse("pace=off").unwrap().pace);
        assert!(Options::parse("pace=on").unwrap().pace);
        assert!(Options::default().fast_memory);
        assert!(!Options::parse("fastmem=off").unwrap().fast_memory);
        assert!(Options::parse("fastmem=on").unwrap().fast_memory);
        for bad in ["slices=0", "frame_hz=0", "utility_partition=2", "speed=11", "slices", "transfers=-1", "transfer_yields=x", "agent=yes", "pace=1", "fastmem=0"] {
            assert!(Options::parse(bad).is_err(), "{bad}");
        }
    }

    /// A level to start at once carries its game type; the companions mean
    /// nothing alone, and a path is not a level's name.
    #[test]
    fn options_carry_the_level_studio_plays() {
        let play = Options::parse("play=lockout variant=king score=5 time_limit=600 hold=1").unwrap().play.unwrap();
        assert_eq!((play.stem.as_str(), play.variant.as_deref(), play.score, play.time_limit, play.hold), ("lockout", Some("king"), Some(5), Some(600), true));
        let seed = "ab".repeat(32);
        let bots = Options::parse(&format!("play=lockout bots=7 skill=heroic live_seed={seed}")).unwrap().play.unwrap();
        assert_eq!((bots.bots, bots.skill.as_deref(), bots.seed), (Some(7), Some("heroic"), Some([0xab; 32])));
        assert!(Options::parse(&format!("play=lockout bots=3 hold=1 live_seed={seed}")).is_err(), "a lobby cannot wait at rest");
        assert_eq!(Options::parse("play=lockout").unwrap().play.unwrap(), Play { stem: "lockout".into(), ..Play::default() });
        for bad in ["play=", "play=maps/lockout", "play=lockout.map", "variant=king", "hold=1", "play=a hold=2", "play=a bots=0", "play=a bots=16", "play=a bots=3", "play=a skill=easy", "bots=3", "play=a score=x", "play=a level=halo1/a10"] {
            assert!(Options::parse(bad).is_err(), "{bad}");
        }
    }

    /// Live is the server, the accounts and the seed; the accounts never
    /// show in Debug.
    #[test]
    fn options_carry_the_pages_live() {
        let seed = "ab".repeat(32);
        let o = Options::parse(&format!("live=https://live.example/&live_accounts=5b5d&live_seed={seed}")).unwrap();
        let live = o.live.unwrap();
        assert_eq!((live.server.as_str(), live.accounts.as_slice(), live.seed), ("https://live.example", &b"[]"[..], [0xab; 32]));
        assert!(!format!("{live:?}").contains("5b5d") && format!("{live:?}").contains("2 bytes"));
        assert_eq!(Options::parse(&format!("live=http://127.0.0.1:5181 live_seed={seed}")).unwrap().live.unwrap().accounts, b"");
        for bad in [
            "live=ftp://x".to_owned(),
            "live=https://x".to_owned(),
            "live_accounts=5b5d".to_owned(),
            "live=https://x live_seed=ab".to_string(),
            format!("live=https://x live_seed={seed} live_accounts=5"),
        ] {
            assert!(Options::parse(&bad).is_err(), "{bad}");
        }
    }
}
