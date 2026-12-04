//! The setter and getter hooks: the retail setting editor asks about a
//! setting number of ours and [`Feed`] answers (docs/extensions/game/adding-ui.md,
//! "The setter and getter").
//!
//! | | Address | Registers in | Out |
//! |---|---|---|---|
//! | setter | `0x2373be` | EAX setting, EBX value, ESI record | nothing |
//! | getter | `0x2374f0` | EAX setting, EDI record | EAX the value |
//!
//! Both are plain `ret`: no stack arguments, and the setter's and the
//! getter's other registers are as the caller left them. A number past the
//! descriptor table (`0x70` entries) is a no-op in retail's setter and 0
//! from its getter, so a number of ours is never a retail one; the hook
//! answers a number the feed owns and continues for every other, and the
//! retail body keeps all of its own.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use guest_layout::points::{SETTING_GET, SETTING_SET};
use hooks::{BuildError, Builder, Flow, Manifest};
use settings::Store;
use variants::record::RECORD_SIZE;

use super::Feed;

/// The page files that ship with the game (`content/ui/settings/`, the
/// `settings` item of the `ui` package), as file name and text.
pub const PAGES: &[(&str, &str)] = &[
    (
        "more-options",
        include_str!("../../../../../content/ui/settings/more-options.yaml"),
    ),
    (
        "graphics",
        include_str!("../../../../../content/ui/settings/graphics.yaml"),
    ),
];

/// The feature name (`features.setting-feed`).
pub const FEATURE: &str = "setting-feed";

/// The hooks on the setter and the getter.
pub struct SettingHooks {
    feed: Arc<Feed>,
    store: Arc<Store>,
}

impl SettingHooks {
    /// The hooks over the shipped pages and `store` (the run's settings,
    /// else their defaults).
    pub fn new(store: Option<Arc<Store>>) -> Result<Self, String> {
        let feed = Feed::from_files(PAGES.iter().copied())?;
        let store =
            store.unwrap_or_else(|| Arc::new(Store::defaults(&crate::setting_defs::defs())));
        Ok(Self {
            feed: Arc::new(feed),
            store,
        })
    }
}

fn read_record(mem: &dyn GuestMemory, at: u32) -> Option<[u8; RECORD_SIZE]> {
    let mut bytes = [0u8; RECORD_SIZE];
    mem.read(at, &mut bytes).ok()?;
    Some(bytes)
}

impl hooks::Feature for SettingHooks {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "The setting setter and getter answer the setting numbers of our pages",
        )
        .doc("docs/extensions/game/adding-ui.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let (feed, store) = (Arc::clone(&self.feed), Arc::clone(&self.store));
        b.raw().before(&SETTING_SET, "our setting numbers' setter", move |c| {
            let (number, value, record) = (c.cpu.eax, c.cpu.ebx as i32, c.cpu.esi);
            if !feed.owns(number) {
                return Ok(Flow::Continue);
            }
            let rt = Arc::clone(c.ctx.runtime());
            let Some(mut bytes) = read_record(&*rt.memory(), record) else {
                logging::warn!(target: "setting_feed", "the record at {record:#x} is unreadable; setting {number} not stored");
                return c.ret(0).map(Flow::Return);
            };
            match feed.set(number, value, &mut bytes, &store) {
                Ok(()) => {
                    let mut mem = rt.memory();
                    if mem.write(record, bytes).is_err() {
                        logging::debug!(target: "setting_feed", "the record at {record:#x} is unwritable");
                    }
                }
                Err(why) => logging::debug!(target: "setting_feed", "{why}"),
            }
            c.ret(0).map(Flow::Return)
        });
        let (feed, store) = (Arc::clone(&self.feed), Arc::clone(&self.store));
        b.raw().before(&SETTING_GET, "our setting numbers' getter", move |c| {
            let (number, record) = (c.cpu.eax, c.cpu.edi);
            if !feed.owns(number) {
                return Ok(Flow::Continue);
            }
            let rt = Arc::clone(c.ctx.runtime());
            let value = read_record(&*rt.memory(), record)
                .and_then(|bytes| feed.get(number, &bytes, &store))
                .unwrap_or(0);
            c.cpu.eax = value as u32;
            c.ret(0).map(Flow::Return)
        });
        // The store's own value and the record's bytes are the state; the
        // hooks keep none.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_pages_make_a_feed() {
        let hooks = SettingHooks::new(None).unwrap();
        assert!(hooks.feed.owns(crate::ui_kit::inject::settings::FIRST_NUMBER));
        assert!(!hooks.feed.owns(0x2f));
    }
}
