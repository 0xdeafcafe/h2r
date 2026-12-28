//! Buttons of the game's own menus that a package sends to another screen
//! (docs/extensions/game/ui-game-buttons.md).
//!
//! A press of one asks for its screen by `SCREEN_REQUEST`, with the screen's
//! loader on the stack. The hook there writes the loader of the screen the
//! package names in its place, and nothing else: the window, the slot and
//! the player are the press's own. Which call is which button is
//! [`data::game_links`](crate::ui_kit::data::game_links)'s table.
//!
//! The packages that are on give their `links.yaml` as the game boots
//! ([`publish`]). With none of them, [`install`] adds no feature and no hook.

use std::sync::{Arc, RwLock};

use guest_layout::points::SCREEN_REQUEST;
use hooks::{BuildError, Builder, Flow, Manifest};

use crate::layout_glue::Gm;
use crate::ui_kit::data::game_links::{Button, Call, Goal, find, parse, takes};

pub const FEATURE: &str = "game-links";

/// A button and where it goes while the package is on.
#[derive(Clone, Debug)]
pub struct Sent {
    pub button: &'static Button,
    pub call: Call,
    pub to: Goal,
    /// The package that says so.
    pub package: String,
}

static SENT: RwLock<Vec<Sent>> = RwLock::new(Vec::new());

/// The buttons the `links.yaml` of these packages send elsewhere, each by
/// its package's id, in load order: the last to name a button has it. And
/// what was wrong, whose buttons stay the game's.
pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> (Vec<Sent>, Vec<String>) {
    let (mut sent, mut wrong) = (Vec::<Sent>::new(), Vec::new());
    for (package, bytes) in files {
        let read = std::str::from_utf8(bytes).map_err(|e| e.to_string()).and_then(|t| parse(t).map_err(|e| e.to_string()));
        let all = match read {
            Ok(all) => all,
            Err(why) => {
                wrong.push(format!("package {package:?}: {why}"));
                continue;
            }
        };
        for (screen, links) in &all {
            for (id, link) in links {
                let (Some(button), Ok(to)) = (find(screen, id), takes(screen, id, &link.open)) else { continue };
                let Ok(call) = button.call else { continue };
                sent.retain(|s| s.call != call);
                sent.push(Sent { button, call, to, package: package.to_owned() });
            }
        }
    }
    (sent, wrong)
}

/// Makes these the buttons [`install`] sends elsewhere.
pub fn publish(sent: Vec<Sent>) {
    *SENT.write().unwrap_or_else(|e| e.into_inner()) = sent;
}

/// The offsets from `esp` at the entry of `SCREEN_REQUEST`: the loader it is
/// asked for, and where `OPEN_SCREEN`, which has four arguments, 0x20 bytes
/// of its own and the old `ebp` below it, returns to.
const LOADER: u32 = 0x10;
const OUTER: u32 = 0x38;

/// The button whose press is the request at `esp`.
pub fn pressed<'a>(mem: &impl Gm, esp: u32, sent: &'a [Sent]) -> Option<&'a Sent> {
    let at = |offset: u32| mem.u32(esp.wrapping_add(offset));
    let (ret, loader) = (at(0)?, at(LOADER)?);
    sent.iter().find(|s| s.call.ret == ret && s.call.loader == loader && (s.call.outer.is_none() || s.call.outer == at(OUTER)))
}

/// Writes the loader of the screen a button is sent to over the one its
/// press asked for. A request of no button in `sent` is left as it is, and so
/// is one for a screen of ours that is not built.
pub fn send<'a>(mem: &mut impl Gm, esp: u32, sent: &'a [Sent], loader_of: impl Fn(&str) -> Option<u32>) -> Option<&'a Sent> {
    let s = pressed(mem, esp, sent)?;
    let loader = match s.to {
        Goal::Ours(name) => loader_of(name),
        Goal::Game(_, loader) => Some(loader),
    };
    let Some(loader) = loader else {
        logging::warn!(target: "ui", "links: {} of {} stays as it is: {} is not built", s.button.text, s.button.screen, s.to.name());
        return None;
    };
    mem.set_u32(esp.wrapping_add(LOADER), loader).then_some(s)
}

/// The hook, for these buttons.
pub struct GameLinks {
    pub sent: Arc<[Sent]>,
}

impl hooks::Feature for GameLinks {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Buttons of the game's menus a package sends elsewhere").doc("docs/extensions/game/ui-game-buttons.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let sent = Arc::clone(&self.sent);
        b.raw()
            .before(&SCREEN_REQUEST, "a package's links", move |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let mut mem = rt.memory();
                if let Some(s) = send(&mut *mem, c.cpu.esp, &sent, crate::list_class::loader_of) {
                    logging::info!(target: "ui", "links: {} of {} opens {}, as package {} says", s.button.text, s.button.screen, s.to.name(), s.package);
                }
                Ok(Flow::Continue)
            })
            // The campaign picker has its own two buttons first.
            .after_feature(crate::campaigns::FEATURE);
        // The buttons are the packages', read as the game boots.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// Adds the hook when a package that is on sends a button elsewhere, and
/// nothing when none does.
pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<bool> {
    let sent = SENT.read().unwrap_or_else(|e| e.into_inner()).clone();
    if sent.is_empty() {
        return Ok(false);
    }
    registry.add(&GameLinks { sent: sent.into() }).map_err(|e| anyhow::anyhow!("a package's links: {e}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::ui_kit::data::game_links::{BUTTONS, OPEN_SCREEN_RET};

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Stack(BTreeMap<u32, u8>);

    impl Gm for Stack {
        fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
            for (i, b) in out.iter_mut().enumerate() {
                match self.0.get(&(addr + i as u32)) {
                    Some(v) => *b = *v,
                    None => return false,
                }
            }
            true
        }
        fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
            for (i, b) in data.iter().enumerate() {
                self.0.insert(addr + i as u32, *b);
            }
            true
        }
    }

    const ESP: u32 = 0x1000;
    const VIDEO: u32 = 0xa000_0000;

    /// The stack as `call` leaves it, for player one on window 5, slot 4.
    fn request(call: Call) -> Stack {
        let mut m = Stack::default();
        for (n, v) in [call.ret, 1, 5, 4, call.loader].into_iter().enumerate() {
            m.set_u32(ESP + 4 * n as u32, v);
        }
        m.set_u32(ESP + OUTER, call.outer.unwrap_or(0x1234));
        m
    }

    fn ours(name: &str) -> Option<u32> {
        (name == "video").then_some(VIDEO)
    }

    fn links(text: &str) -> Vec<Sent> {
        let (sent, wrong) = read([("mine", text.as_bytes())]);
        assert!(wrong.is_empty(), "{wrong:?}");
        sent
    }

    fn all_calls() -> Vec<Call> {
        BUTTONS.iter().filter_map(|b| b.call.ok()).collect()
    }

    fn plan(links: Option<Vec<Sent>>) -> String {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        r.add(&crate::community_variants::GuestCalls).unwrap();
        publish(links.unwrap_or_default());
        install(&mut r).unwrap();
        publish(Vec::new());
        r.build(&hooks::Base).unwrap().text()
    }

    /// With no package that sends a button elsewhere the plan is the one
    /// without this module, and no request is written to.
    #[test]
    fn with_no_package_nothing_differs_from_retail() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        r.add(&crate::community_variants::GuestCalls).unwrap();
        let without = r.build(&hooks::Base).unwrap().text();
        assert_eq!(plan(None), without);
        assert_ne!(plan(Some(links("\"game:6\":\n  row.4: { text: \"Settings\", open: video }\n"))), without);

        assert!(read([]).0.is_empty());
        assert!(links("# nothing\n").is_empty());
        for call in all_calls() {
            let mut m = request(call);
            assert!(send(&mut m, ESP, &[], ours).is_none());
            assert_eq!(m, request(call));
        }
    }

    /// Only the loader is written: the player, the window and the slot are
    /// the press's own. Every other button goes where it did.
    #[test]
    fn one_button_is_sent_and_the_others_are_left() {
        let sent = links("\"game:6\":\n  row.4: { text: \"Settings\", open: video }\n");
        for call in all_calls() {
            let mut m = request(call);
            let hit = send(&mut m, ESP, &sent, ours).is_some();
            let mut want = request(call);
            if call.ret == 0x0023_0b2a {
                want.set_u32(ESP + LOADER, VIDEO);
            }
            assert_eq!((hit, &m), (call.ret == 0x0023_0b2a, &want), "{call:x?}");
        }
    }

    /// Player profiles and Game variants are one call: the loader says which
    /// row was pressed.
    #[test]
    fn rows_that_share_a_call_are_told_apart() {
        let sent = links("\"game:19\":\n  row.0: { text: \"Player profiles\", open: video }\n");
        let row = |id| find("game:19", id).unwrap().call.unwrap();
        assert_eq!(row("row.0").ret, row("row.1").ret);
        assert!(pressed(&request(row("row.0")), ESP, &sent).is_some());
        assert!(pressed(&request(row("row.1")), ESP, &sent).is_none());
    }

    /// OptiMatch asks through the opener most menus use: another that opens
    /// the same screen is not that button.
    #[test]
    fn a_press_behind_the_opener_is_told_by_who_called_it() {
        let sent = links("\"game:186\":\n  row.1: { text: \"OptiMatch\", open: \"game:19\" }\n");
        let call = find("game:186", "row.1").unwrap().call.unwrap();
        assert_eq!(call.ret, OPEN_SCREEN_RET);
        let mut m = request(call);
        assert_eq!(send(&mut m, ESP, &sent, ours).unwrap().to.name(), "game:19");
        assert_eq!(m.u32(ESP + LOADER), Some(0x0023_0691));
        assert!(pressed(&request(Call { outer: Some(0x0014_0000), ..call }), ESP, &sent).is_none());
        assert!(pressed(&request(Call { loader: 0x0023_0616, ..call }), ESP, &sent).is_none());
    }

    #[test]
    fn a_screen_that_is_not_built_leaves_the_press_as_it_was() {
        let sent = links("\"game:6\":\n  row.4: { text: \"Settings\", open: voice }\n");
        let call = find("game:6", "row.4").unwrap().call.unwrap();
        let mut m = request(call);
        assert!(send(&mut m, ESP, &sent, ours).is_none());
        assert_eq!(m, request(call));
    }

    #[test]
    fn the_last_package_has_the_button_and_a_wrong_file_changes_nothing() {
        let to = |open: &str| format!("\"game:6\":\n  row.4: {{ text: \"Settings\", open: {open} }}\n");
        let (a, b, bad) = (to("video"), to("voice"), to("campaigns"));
        let (sent, wrong) = read([("a", a.as_bytes()), ("b", b.as_bytes()), ("c", bad.as_bytes())]);
        assert_eq!(sent.iter().map(|s| (s.package.as_str(), s.to.name())).collect::<Vec<_>>(), [("b", "voice")]);
        assert_eq!(wrong.len(), 1);
        assert!(wrong[0].contains("\"c\"") && wrong[0].contains("row.4.open"), "{}", wrong[0]);
    }
}
