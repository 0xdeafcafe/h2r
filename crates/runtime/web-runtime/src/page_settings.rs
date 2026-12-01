//! The game's settings in the browser (docs/runtime/web-runtime/web-runtime.md,
//! "Kept between visits"): the native host's `settings.toml`, held as text by the
//! page. The page hands its kept text in before `h2rt_init`
//! ([`set_text`], `h2rt_settings_load`); `services::attach` makes the
//! plan's one settings store from it ([`store`], `game::plan::text_settings`),
//! so every settings page, the skulls, the HUD position and the Graphics
//! rows start where the visitor left them. Each save goes into the store's
//! text; after a step the worker asks for it ([`changed`],
//! `h2rt_settings`) and keeps it when it moved.

use std::cell::RefCell;

thread_local! {
    /// The page's text, until `attach` loads it.
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
    /// The plan's store, and the revision the page last took.
    static STORE: RefCell<Option<(game::plan::Settings, u64)>> = const { RefCell::new(None) };
}

/// The page's kept `settings.toml` text, for the next [`store`].
pub fn set_text(text: String) {
    TEXT.with(|t| *t.borrow_mut() = text);
}

/// The plan's settings store, from the page's text ([`set_text`]; empty:
/// every setting at its default), kept for [`changed`]. Each problem the
/// load met goes to `report`.
pub fn store(report: impl Fn(&str)) -> game::plan::Settings {
    let text = TEXT.with(|t| std::mem::take(&mut *t.borrow_mut()));
    let (store, problems) = game::plan::text_settings(&text);
    for p in &problems {
        report(&format!("settings: {p}"));
    }
    // A load that rewrote a value the game does not know is a change the
    // page keeps.
    STORE.with(|s| *s.borrow_mut() = Some((std::sync::Arc::clone(&store), 0)));
    store
}

/// The store's text when it changed since the last call (or since the
/// load), for the page to keep; `None` when it did not or before [`store`].
pub fn changed() -> Option<String> {
    STORE.with(|s| {
        let mut s = s.borrow_mut();
        let (store, taken) = s.as_mut()?;
        let now = store.revision();
        if now == *taken {
            return None;
        }
        *taken = now;
        store.text()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's text in, a settings page's save out, and the text out
    /// loads back to the same value: the round trip `h2rt_settings_load`
    /// and `h2rt_settings` make across visits.
    #[test]
    fn the_settings_text_round_trips_through_the_page() {
        let key = game::setting_defs::HUD_POSITION.key;
        set_text(String::new());
        let first = store(|p| panic!("{p}"));
        assert_eq!(changed(), None, "nothing saved yet");
        let before = first.state(key).unwrap().saved;
        // A row press on the HUD Position page.
        first.step(key).unwrap();
        let other = first.state(key).unwrap().saved;
        assert_ne!(other, before);
        let text = changed().expect("a save is a change");
        assert_eq!(changed(), None, "taken once");

        set_text(text);
        let second = store(|p| panic!("{p}"));
        assert_eq!(second.get(key), Some(other));
        assert_eq!(changed(), None);
    }
}
