//! The person's own computer beside the app (docs/apps/device-play/device-link.md).
//!
//! Only a build that `h2-device` makes has any of it: the feature `link` is
//! off in every package given to others, and there each call here answers as
//! if no computer were near. With it, nothing listens until the person has
//! paired this device.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::Layout;

/// The folders and the socket the link uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Where {
    /// What `devicectl` or `adb` writes to and reads from.
    pub shared: PathBuf,
    /// What only the app reads: the pairing.
    pub private: PathBuf,
    /// What the computer sent. It may be sent again.
    pub content: PathBuf,
    /// Where a sent module is loaded from, where the system lets one be.
    pub module: Option<PathBuf>,
    /// The game's agent, which only the link reaches.
    pub agent: PathBuf,
}

/// The game runs in this app, so its agent needs no socket's file, which tvOS
/// refuses (`agent_proto::local_socket::inside`).
const AGENT: &str = "inside:game";

impl Where {
    /// The tvOS and iOS apps: everything in Caches, which a computer reaches
    /// with `devicectl device copy`. Executable code stays in the app.
    pub fn for_apple(caches: &Path) -> Self {
        Self {
            shared: caches.join("H2Link"),
            private: caches.join("H2Paired"),
            content: caches.join("H2Content"),
            module: None,
            agent: PathBuf::from(AGENT),
        }
    }

    /// The Quest app: `files` is its folder on the shared storage, `inside`
    /// the one no other app reaches, and a cable only as the app itself
    /// (`adb shell run-as`), which a build for others does not allow.
    pub fn for_android(files: &Path, inside: &Path) -> Self {
        Self {
            shared: inside.join("H2Link"),
            private: inside.join("paired"),
            content: files.join("H2Content"),
            module: Some(inside.join("module")),
            agent: PathBuf::from(AGENT),
        }
    }
}

/// What an app that a computer's Play made says before the game's files are
/// there, on its own or while it waits.
pub const NOT_SENT: &str = "Halo 2 is not here yet: the game needs it.\n\
     Press Play on this device in ick to send it.\n\
     The game starts once it is here.";

/// Whether `layout` with what was sent has enough to play: Halo 2, sent or
/// copied by hand. Halo 1's and Halo 3's levels can follow.
pub fn ready(layout: &Layout, at: &Where) -> bool {
    let by_hand = layout.external_games.as_ref();
    by_hand.is_some_and(|games| games.join("Incoming/ready").is_file())
        || with_sent(layout.clone(), at).missing().is_empty()
}

/// `layout` with what the computer sent in place of what the app came with.
pub fn with_sent(mut layout: Layout, at: &Where) -> Layout {
    let disc = at.content.join("disc");
    if disc.join("default.xbe").is_file() && disc.join("maps/mainmenu.map").is_file() {
        layout.disc = disc;
        layout.external_games = None;
    }
    let seed = at.content.join("seed");
    if seed.is_dir() {
        layout.sent_cache = Some(seed);
    }
    if let Some(dir) = &at.module {
        let module = dir.join(crate::layout::ANDROID_MODULE);
        let stamp = module.with_added_extension("stamp");
        if module.is_file() && stamp.is_file() {
            layout.module = module;
            layout.stamp = stamp;
        }
    }
    layout
}

/// The environment of a game started as `level` and `play` say.
pub fn start_environment(at: &Where, level: Option<&str>, play: bool) -> Vec<(&'static str, OsString)> {
    let mut out = vec![("H2_AGENT", at.agent.clone().into_os_string())];
    if let Some(level) = level {
        out.push(("H2_LEVEL", level.into()));
    }
    if play {
        out.push(("H2_MAP_DIR", at.content.join("play").into_os_string()));
    }
    out
}

pub use linked::*;

#[cfg(all(feature = "link", unix))]
mod linked {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use anyhow::Context;
    use boot::maps_coming;
    use device_link::host::{App, Following, Host, Next, Said, begin as listen};
    use device_link::store::Places;
    use device_link::wire::{Bots, Wishes};

    use super::{Layout, OsString, Where, ready, with_sent};

    struct Link {
        host: Host,
        at: Where,
        /// Where the app would find the game without the link.
        layout: Layout,
    }

    static LINK: OnceLock<Option<Link>> = OnceLock::new();

    fn link() -> Option<&'static Link> {
        LINK.get()?.as_ref()
    }

    /// Listens for the paired computer, if there is one. The app's first act:
    /// what it prints from here on is the log the computer follows, and goes
    /// to `also`. `layout` is where the app would find the game without it.
    pub fn begin(at: Where, layout: &Layout, also: Option<fn(&str)>) {
        LINK.get_or_init(|| {
            let missing = !ready(layout, &at);
            // The folder a person can copy the disc to by hand is there while
            // the app waits.
            if missing && let Err(e) = layout.prepare_import() {
                eprintln!("device link: {e:#}");
            }
            let app = App {
                shared: at.shared.clone(),
                private: at.private.clone(),
                places: Places {
                    content: at.content.clone(),
                    data: layout.data.clone(),
                    module: at.module.clone(),
                },
                commit: app::BuildInfo::baked().sha.to_owned(),
            };
            let held = missing.then(|| super::NOT_SENT.to_owned());
            match listen(app, held) {
                Ok(host) => host.map(|host| {
                    if let Err(e) = host.tail().catch(also) {
                        eprintln!("device link: no log for the computer: {e}");
                    }
                    Link { host, at, layout: layout.clone() }
                }),
                // The game plays without a computer.
                Err(e) => {
                    eprintln!("device link: {e:#}");
                    None
                }
            }
        });
    }

    /// Whether a paired computer may be there.
    pub fn on() -> bool {
        link().is_some()
    }

    /// The words to show while the game waits for the computer.
    pub fn held() -> Option<String> {
        said().map(Said::words)
    }

    /// The same in its parts (`Said::parts`).
    pub fn held_parts() -> Option<String> {
        said().map(|said| said.parts())
    }

    fn said() -> Option<Said> {
        let Link { host, at, layout } = link()?;
        match host.next(|| ready(layout, at)) {
            Next::Wait(why) => Some(match host.coming() {
                Some(coming) => coming.said(live_hle::mods::level_title),
                None => match host.following().queue.full {
                    Some(held) => Said::full(held),
                    None => Said::plain(&why),
                },
            }),
            Next::Go(_) => None,
        }
    }

    /// How much of what the computer sends is here, 0 to 1, while it does.
    pub fn share() -> Option<f32> {
        let coming = link()?.host.coming()?;
        (coming.all > 0).then(|| (coming.came as f64 / coming.all as f64) as f32)
    }

    pub fn arrange(layout: Layout) -> Layout {
        match link() {
            Some(link) => with_sent(layout, &link.at),
            None => layout,
        }
    }

    /// What the computer asked of this start.
    pub fn environment() -> Vec<(&'static str, OsString)> {
        let Some(link) = link() else {
            return Vec::new();
        };
        let Next::Go(start) = link.host.next(|| false) else {
            return Vec::new();
        };
        super::start_environment(&link.at, start.level.as_deref(), start.play)
    }

    /// The settings of this run only.
    pub fn flags() -> Vec<settings::Flag> {
        let Some(Next::Go(start)) = link().map(|l| l.host.next(|| false)) else {
            return Vec::new();
        };
        start
            .set
            .into_iter()
            .map(|(key, value)| settings::Flag {
                key,
                value,
                flag: "--set",
            })
            .collect()
    }

    /// The level of this start with its game type, its bots and its
    /// mission. Nothing where the environment says all there is to it.
    pub fn level(layout: &Layout) -> anyhow::Result<Option<boot::level_boot::Request>> {
        let Some(Next::Go(start)) = link().map(|l| l.host.next(|| false)) else {
            return Ok(None);
        };
        let Some(level) = start.level else {
            return Ok(None);
        };
        if start.variant.is_none() && start.bots.is_none() && start.mission.is_none() {
            return Ok(None);
        }
        let mut request = boot::level_boot::resolve_in(
            &layout.disc,
            Some(&layout.data),
            &level,
            Default::default(),
        )?;
        if let Some(variant) = &start.variant {
            request.set_variant(variant)?;
        }
        if let Some(bots) = &start.bots {
            seat(&request, bots)?;
        }
        if let Some(mission) = &start.mission {
            let mission = content::campaign_list::LevelInfo::parse(mission)
                .context("the mission the computer sent")?;
            boot::level_boot::set_mission(&request, &mission)?;
        }
        Ok(Some(request))
    }

    /// The boot then hosts the level for them, on this device alone.
    fn seat(level: &boot::level_boot::Request, bots: &Bots) -> anyhow::Result<()> {
        use boot::editor_bots::{Difficulty, Request, request};
        anyhow::ensure!(
            level.kind == boot::level_boot::Kind::Multiplayer,
            "bots play multiplayer levels, and {} is a campaign level",
            level.name
        );
        Difficulty::parse(&bots.difficulty)
            .and_then(|difficulty| Request::new(bots.count, difficulty))
            .and_then(request)
            .map_err(anyhow::Error::msg)
    }

    pub fn runs(module: &str) {
        if let Some(link) = link() {
            link.host.runs(link.at.agent.clone(), module.to_owned());
        }
    }

    pub fn ended(why: &str) {
        if let Some(link) = link() {
            link.host.ended(why);
        }
    }

    /// Between the game's slices: tells it which maps still come, and the
    /// computer what the game wants. A few times a second is often enough.
    pub fn tick() {
        const EVERY: Duration = Duration::from_millis(200);
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let Some(link) = link() else {
            return;
        };
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        *last = Some(Instant::now());
        maps_coming::tell(coming(link.host.following()));
        let wants = maps_coming::wants();
        link.host.wishes(Wishes {
            plays: wants.plays,
            picked: wants.picked,
        });
    }

    /// What the panel calls the map `name`.
    fn title(name: &str) -> String {
        match name {
            "shared" => "What every map needs".to_owned(),
            "single_player_shared" => "What the campaign needs".to_owned(),
            level => live_hle::mods::level_title(level),
        }
    }

    /// The same in the game's own words.
    fn coming(following: Following) -> maps_coming::Coming {
        let levels = following
            .queue
            .levels
            .into_iter()
            .map(|l| maps_coming::Level {
                name: l.name,
                needs: l.needs,
            });
        maps_coming::Coming {
            comes: following.comes,
            left: following.queue.left,
            full: following.queue.full,
            levels: levels.collect(),
            now: following.now.map(|(path, came, all)| {
                let file = path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let name = file.strip_suffix(".map").unwrap_or(&file);
                maps_coming::Now {
                    name: name.to_owned(),
                    title: title(name),
                    came,
                    all,
                }
            }),
        }
    }

    /// The app is on the screen again.
    pub fn woke() {
        if let Some(link) = link() {
            link.host.woke();
        }
    }
}

#[cfg(not(all(feature = "link", unix)))]
mod linked {
    use super::{Layout, OsString, Where};

    pub fn begin(_: Where, _: &Layout, _: Option<fn(&str)>) {}

    pub fn on() -> bool {
        false
    }

    pub fn held_parts() -> Option<String> {
        None
    }

    pub fn held() -> Option<String> {
        None
    }

    pub fn share() -> Option<f32> {
        None
    }

    pub fn arrange(layout: Layout) -> Layout {
        layout
    }

    pub fn environment() -> Vec<(&'static str, OsString)> {
        Vec::new()
    }

    pub fn flags() -> Vec<settings::Flag> {
        Vec::new()
    }

    pub fn level(_: &Layout) -> anyhow::Result<Option<boot::level_boot::Request>> {
        Ok(None)
    }

    pub fn runs(_: &str) {}

    pub fn ended(_: &str) {}

    pub fn tick() {}

    pub fn woke() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-host-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_sent_disc_is_played_only_when_it_is_whole() {
        let dir = temp("disc");
        let at = Where::for_apple(&dir.join("Caches"));
        let app = Layout::new(&dir.join("H2.app"), &dir.join("Caches"), None);
        assert_eq!(with_sent(app.clone(), &at), app);
        let disc = at.content.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        std::fs::write(disc.join("default.xbe"), b"XBEH").unwrap();
        assert_eq!(with_sent(app.clone(), &at), app);
        std::fs::write(disc.join("maps/mainmenu.map"), b"menu").unwrap();
        std::fs::create_dir_all(at.content.join("seed")).unwrap();
        let sent = with_sent(app.clone(), &at);
        assert_eq!(sent.disc, disc);
        assert_eq!(sent.external_games, None);
        assert_eq!(sent.sent_cache, Some(at.content.join("seed")));
        assert_eq!(sent.module, app.module, "code stays in an Apple app");
        assert_eq!(sent.data, app.data);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_headset_loads_a_sent_module_with_its_stamp() {
        let dir = temp("module");
        let at = Where::for_android(&dir.join("files"), &dir.join("inside"));
        let app = Layout::for_android(&dir.join("files"), &dir.join("lib"));
        let module = at.module.clone().unwrap().join("libh2game.so");
        std::fs::create_dir_all(module.parent().unwrap()).unwrap();
        std::fs::write(&module, b"new").unwrap();
        assert_eq!(with_sent(app.clone(), &at).module, app.module, "no stamp");
        std::fs::write(module.with_added_extension("stamp"), b"stamp").unwrap();
        let sent = with_sent(app, &at);
        assert_eq!(sent.module, module);
        assert_eq!(sent.stamp, module.with_added_extension("stamp"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_start_says_its_level_and_maps_in_the_environment() {
        let at = Where::for_android(Path::new("/f"), Path::new("/i"));
        assert_eq!(
            start_environment(&at, None, false),
            [("H2_AGENT", OsString::from("inside:game"))]
        );
        assert_eq!(
            start_environment(&at, Some("coagulation"), true)[1..],
            [
                ("H2_LEVEL", OsString::from("coagulation")),
                ("H2_MAP_DIR", OsString::from("/f/H2Content/play")),
            ]
        );
    }

    #[cfg(not(all(feature = "link", unix)))]
    #[test]
    fn a_build_for_others_has_no_link() {
        let dir = temp("none");
        let layout = Layout::new(&dir, &dir, None);
        begin(Where::for_apple(&dir), &layout, None);
        assert!(!on() && held().is_none() && flags().is_empty());
        assert!(
            !dir.join("H2Link").exists(),
            "nothing for a computer to find"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
