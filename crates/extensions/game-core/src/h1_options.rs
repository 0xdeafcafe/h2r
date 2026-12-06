//! The sandbox a level is played in, as one "Sandbox" row on the pregame
//! screens (docs/tools/h1/asset-store.md, "Settings").
//!
//! - **Campaign:** on the Skulls page between the difficulty and a Halo 1
//!   level (`crate::skulls_screen`), under Start Level and above the
//!   skulls: [`CAMPAIGN`]. A on it opens the value picker.
//! - **Multiplayer:** a "Sandbox..." row on a custom game's Game Setup
//!   dialog, next to the map and game type, for every map
//!   (`crate::h1_options_row`), opens the Sandbox page ([`page`]): the
//!   shared settings dialog (`crate::ui_kit::settings`) its doc declares,
//!   `content/ui/screens/h1-options.yaml`, with the [`MULTIPLAYER`] row, its
//!   name and its choice ("Sandbox  Halo 1"). The focused row's help is
//!   under the rows, and the value picker A opens says what the option does
//!   and what each choice means (docs/extensions/game/ui-builder.md "The
//!   settings dialog").
//!
//! The row is the `game.sandbox` setting ([`OptionRow`]): the level's own
//! game ("Native"), or a sandbox of the set. A opens the value picker on
//! either page; left or right steps to the next choice. The store saves it
//! and ([`install_switches`]) `crate::sandbox::set` puts it in force at
//! once: the vfs level backend reads it at the level's next open. The
//! health model and the HUD follow the image that open serves, not this
//! row.

use std::sync::Arc;

use settings::{Choice, Def, Kind, Store, Value};

use crate::setting_defs::GAME_SANDBOX;
use crate::ui_kit::ids::{self, Family};
use crate::ui_kit::screen::KitScreen;
use crate::ui_kit::settings::Bindings;

/// The Skulls page's option rows' string ids: per row a label per choice
/// and its description.
pub const IDS: Family = ids::family("h1 options");
/// The multiplayer page's string ids ([`page`]).
pub const PAGE_IDS: Family = ids::family("h1-options");
/// Rows' strings start here, [`PER_ROW`] ids each.
const ROW_IDS: u32 = 4;
/// Most choices a row has.
const MAX_CHOICES: u32 = 4;
const PER_ROW: u32 = MAX_CHOICES + 1;

/// One option: a setting of a few choices.
pub struct OptionRow {
    pub def: &'static Def,
    /// The row's name, before its value ("Sandbox: Halo 1").
    pub label: &'static str,
    /// What each choice means, in the setting's order, read after the
    /// choice's name; short, for the five lines of the description pane.
    pub means: &'static [&'static str],
    /// What the value picker A opens says: what the option does, what
    /// each choice means and when it takes effect, in a few short
    /// sentences (`crate::ui_kit::settings::EXPLAIN_UNITS` at most). The
    /// multiplayer page's rows say the same in their doc.
    pub explain: &'static str,
}

/// An option is its setting.
impl PartialEq for OptionRow {
    fn eq(&self, other: &Self) -> bool {
        self.def.key == other.def.key
    }
}
impl Eq for OptionRow {}
impl std::fmt::Debug for OptionRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OptionRow({})", self.def.key)
    }
}

pub static SANDBOX: OptionRow = OptionRow {
    def: &GAME_SANDBOX,
    label: "Sandbox",
    means: &["its own game's.", "Halo 1's.", "Halo 2's.", "Halo 3's."],
    explain: "Which game's weapons, vehicles, characters and health this \
              level plays with. Native keeps the level's own game's. Halo 1, \
              Halo 2 or Halo 3 swaps in that game's. From the next load.",
};

/// The campaign's options, above the skulls on the Skulls page.
pub static CAMPAIGN: &[&OptionRow] = &[&SANDBOX];
/// A multiplayer game's options, on the Sandbox page: its doc's rows, in
/// order.
pub static MULTIPLAYER: &[&OptionRow] = &[&SANDBOX];
/// Every row, each once: the order its strings are numbered in.
pub static ALL: &[&OptionRow] = &[&SANDBOX];

const _: () = assert!(ROW_IDS + PER_ROW * 1 <= IDS.len);

fn index(row: &OptionRow) -> u32 {
    ALL.iter()
        .position(|r| std::ptr::eq(*r, row))
        .expect("every option is in ALL") as u32
}

/// `row`'s choices, in order.
pub fn choices(row: &OptionRow) -> &'static [Choice] {
    match row.def.kind {
        Kind::Choice(c) => c,
        _ => panic!("{}: an option row is a choice", row.def.key),
    }
}

/// The label id of `row` showing its choice `i`.
pub fn label_id(row: &OptionRow, i: usize) -> u32 {
    IDS.base + ROW_IDS + PER_ROW * index(row) + (i as u32).min(MAX_CHOICES - 1)
}

/// The description id of `row`.
pub fn description_id(row: &OptionRow) -> u32 {
    IDS.base + ROW_IDS + PER_ROW * index(row) + MAX_CHOICES
}

/// `row`'s label showing choice `i`: "Sandbox: Halo 1".
pub fn label(row: &OptionRow, i: usize) -> String {
    format!("{}: {}", row.label, choices(row)[i].label)
}

/// `row`'s description: every choice, said plainly.
pub fn description(row: &OptionRow) -> String {
    choices(row)
        .iter()
        .zip(row.means)
        .map(|(c, m)| format!("{}: {m}", c.label))
        .collect::<Vec<_>>()
        .join(" ")
}

static STRINGS: std::sync::LazyLock<Vec<(u32, String)>> = std::sync::LazyLock::new(|| {
    let mut v = Vec::new();
    for r in ALL {
        for i in 0..choices(r).len() {
            v.push((label_id(r, i), label(r, i)));
        }
        v.push((description_id(r), description(r)));
    }
    v
});

/// Every string the Skulls page's option rows show.
pub fn strings() -> Vec<(u32, &'static str)> {
    STRINGS.iter().map(|(i, t)| (*i, t.as_str())).collect()
}

/// The index of `row`'s choice in `store`.
pub fn current(store: &Store, row: &OptionRow) -> usize {
    let v = match store.get(row.def.key) {
        Some(Value::Int(v)) => v,
        _ => match row.def.default {
            Value::Int(v) => v,
            _ => 0,
        },
    };
    choices(row).iter().position(|c| c.value == v).unwrap_or(0)
}

/// The name of `row`'s choice in `store` ("Halo 1").
pub fn current_label(store: &Store, row: &OptionRow) -> &'static str {
    choices(row)[current(store, row)].label
}

/// Sets `row` to its choice `i`, saved at once; what to log.
pub fn choose(store: &Store, row: &OptionRow, i: usize) -> String {
    let c = &choices(row)[i.min(choices(row).len() - 1)];
    match store.set(row.def.key, Value::Int(c.value)) {
        Ok(o) if !o.changed => format!(
            "h1 options: {} stays {}",
            row.def.key,
            current_label(store, row)
        ),
        Ok(o) => match o.not_saved {
            None => format!("h1 options: {} -> {}", row.def.key, c.label),
            Some(why) => format!("h1 options: {} -> {}; not saved: {why}", row.def.key, c.label),
        },
        Err(e) => format!("h1 options: {}: {e}", row.def.key),
    }
}

/// Steps `row` to its next choice, wrapping, saved at once; what to log.
pub fn step(store: &Store, row: &OptionRow) -> String {
    choose(store, row, (current(store, row) + 1) % choices(row).len())
}

/// The value picker's pick for `row`: its choices in order, the one held
/// focused, what they mean on the right.
pub fn pick(store: &Arc<Store>, row: &'static OptionRow) -> crate::ui_kit::picker::Pick {
    let held = Arc::clone(store);
    let set = Arc::new(move |i: usize| choose(&held, row, i));
    crate::ui_kit::picker::Pick::new(
        row.label,
        choices(row).iter().map(|c| c.label.to_string()).collect(),
        current(store, row),
        row.explain,
        set,
    )
    .over(crate::ui_kit::view::Opener::GAME_SETUP)
}

/// Puts `game.sandbox` in force from `store` now, and again each time it
/// changes (`crate::sandbox::install`). Once, at boot.
pub fn install_switches(store: &Store) {
    crate::sandbox::install(store);
}

/// The rows' part of a screen that shows `rows` first: row `row`'s option.
pub fn option_at(rows: &[&'static OptionRow], row: i16) -> Option<&'static OptionRow> {
    usize::try_from(row).ok().and_then(|r| rows.get(r).copied())
}

/// The multiplayer screen's id for `Open` rows and the loader registry.
pub const SCREEN: &str = "h1-options";

/// The Sandbox page over `store`: the shared settings dialog
/// (`crate::ui_kit::settings`) its doc declares,
/// `content/ui/screens/h1-options.yaml`: its header, the [`MULTIPLAYER`]
/// row (the choice's name in its value column), and the Game Setup row's
/// text and help (`settings.caller`). Its class is
/// `features.h1-options-screen` (`crate::h1_options_row::SCREEN_FEATURE`).
pub fn page(store: Arc<Store>) -> KitScreen {
    crate::ui_kit::settings::screen(
        crate::h1_options_row::SCREEN_FEATURE,
        SCREEN,
        PAGE_IDS,
        Some(store),
        Bindings::new(),
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_class::Rows;
    use crate::setting_defs::ALL as DEFS;
    use crate::ui::Chosen;

    fn store_at(dir: &std::path::Path) -> Store {
        Store::load(DEFS, Some(&settings::path_in(dir)), &|_| None, &[]).0
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("h2-h1opt-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn doc() -> Arc<crate::ui_kit::data::ScreenDoc> {
        crate::ui_kit::data::require(SCREEN).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn each_screen_lists_the_sandbox_row_native_by_default() {
        let s = Store::defaults(DEFS);
        for rows in [MULTIPLAYER, CAMPAIGN] {
            let names: Vec<&str> = rows.iter().map(|r| r.label).collect();
            assert_eq!(names, ["Sandbox"]);
        }
        assert_eq!(current(&s, &SANDBOX), 0);
        assert_eq!(current_label(&s, &SANDBOX), "Native");
        assert_eq!(label(&SANDBOX, 1), "Sandbox: Halo 1");
        assert_eq!(label(&SANDBOX, 2), "Sandbox: Halo 2");
        let names: Vec<&str> = choices(&SANDBOX).iter().map(|c| c.name).collect();
        assert_eq!(names, ["native", "halo1", "halo2", "halo3"], "the sandbox ids");
    }

    #[test]
    fn strings_are_distinct_ours_and_in_the_family() {
        let v = strings();
        let mut ids: Vec<u32> = v.iter().map(|(i, _)| *i).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), v.len());
        assert!(ids.iter().all(|i| IDS.owns(*i)));
        assert!(ids.iter().all(|i| crate::layout_glue::is_ours(*i)));
        assert_ne!(label_id(&SANDBOX, 0), label_id(&SANDBOX, 1));
        // A description fits the pane's five lines (the kit's disc check
        // measures it; a skull's, at most 140, does).
        for r in ALL {
            let d = description(r);
            assert!(d.encode_utf16().count() <= 120, "{d}");
        }
        assert_eq!(
            description(&SANDBOX),
            "Native: its own game's. Halo 1: Halo 1's. Halo 2: Halo 2's. Halo 3: Halo 3's."
        );
    }

    /// The multiplayer page is the shared settings dialog: its row is
    /// [`MULTIPLAYER`]'s, its name and its choice alone in Quick Options'
    /// two columns, its header the same whatever has the focus, and the
    /// focused row's help under the rows.
    #[test]
    fn the_multiplayer_page_is_the_shared_settings_dialog() {
        use crate::ui_kit::dialog::{DialogBase, SETTINGS_HELP_TEXT};
        use crate::ui_kit::spec::{Describe, ScreenSpec, ValueStyle};
        let d = doc();
        let keys: Vec<&str> = d.rows.values().filter_map(|r| r.setting.as_deref()).collect();
        let options: Vec<&str> = MULTIPLAYER.iter().map(|r| r.def.key).collect();
        assert_eq!(keys, options, "a row per multiplayer option, in order");
        for (r, o) in d.rows.values().zip(MULTIPLAYER) {
            assert_eq!(r.text, o.label);
            assert_eq!(r.explain.as_deref(), Some(o.explain), "{}: the Skulls page says the same", o.label);
        }
        let p = page(Arc::new(Store::defaults(DEFS)));
        assert!(p.slots() <= PAGE_IDS.len);
        let s = p.spec();
        assert_eq!(s.style, ValueStyle::Setting);
        let dialog = s.dialog.as_ref().expect("a dialog");
        assert_eq!(dialog.base, DialogBase::QuickOptions);
        assert_eq!(dialog.rows, s.rows);
        assert_eq!(s.description.map(|b| b.rect), Some(SETTINGS_HELP_TEXT.rect));
        let (label, value) = s.rows[0].cells(s.style);
        assert_eq!((label.as_str(), value.as_deref()), ("Sandbox", Some("Native")));
        assert_eq!(s.help, None, "no page line in place of the rows'");
        let caller = d.settings.clone().and_then(|s| s.caller).expect("a caller");
        assert_eq!(caller.label, "Sandbox...");
        for (row, r) in d.rows.values().enumerate() {
            let focused = ScreenSpec {
                focus: row,
                ..s.clone()
            };
            assert_eq!(focused.description_text(), r.help.clone());
            assert!(Rows::description(&p, row as i16).is_some_and(|id| PAGE_IDS.owns(id)));
        }
        assert_eq!(Rows::description(&p, 1), None);
        // The Game Setup row's text and help are the page's own slots.
        assert_ne!(p.row_label_id(), p.title());
        assert!(p.row_help_id().is_some_and(|id| PAGE_IDS.owns(id)));
    }

    /// Every option has an explanation for the value picker that is
    /// player copy and fits its block.
    #[test]
    fn every_option_has_real_picker_copy() {
        use crate::ui_kit::dialog::PICKER_HELP_TEXT;
        use crate::ui_kit::spec::{fallback, wrap};
        let width = i32::from(PICKER_HELP_TEXT.rect[3]) - i32::from(PICKER_HELP_TEXT.rect[1]);
        let height = i32::from(PICKER_HELP_TEXT.rect[0]) - i32::from(PICKER_HELP_TEXT.rect[2]);
        for r in ALL {
            let e = r.explain;
            assert!(!e.is_empty(), "{}", r.label);
            assert!(e.encode_utf16().count() <= crate::ui_kit::settings::EXPLAIN_UNITS, "{}: {e}", r.label);
            let lines = wrap(e, width, &fallback::width).len() as i32;
            assert!(lines * fallback::LINE <= height, "{}: {lines} lines", r.label);
            let lower = e.to_lowercase();
            for bad in ["docs/", "todo", "placeholder", "lorem", "tbd"] {
                assert!(!lower.contains(bad), "{}: {e}", r.label);
            }
        }
    }

    /// Left and right step through the choices, A opens the value picker
    /// whose choice is saved too; a store loaded again has it.
    #[test]
    fn stepping_saves_and_a_new_run_reads_it() {
        use crate::ui_kit::spec::Describe;
        let dir = scratch("step");
        let s = Arc::new(store_at(&dir));
        let p = page(Arc::clone(&s));
        let value = |row: usize| {
            let spec = p.spec();
            spec.rows[row].cells(spec.style).1.unwrap_or_default()
        };
        assert_eq!(value(0), "Native");
        let line = p.sideways(0, true).unwrap();
        assert!(line.contains("game.sandbox"), "{line}");
        assert_eq!(value(0), "Halo 1");
        assert_eq!(p.press(0), Chosen::Open(crate::ui_kit::picker::NAME));
        let pick = crate::ui_kit::picker::current().expect("the picker's pick");
        assert_eq!(pick.title, "SANDBOX");
        assert_eq!(pick.values, ["Native", "Halo 1", "Halo 2", "Halo 3"]);
        assert_eq!(pick.current, 1);
        assert_eq!(pick.description, SANDBOX.explain);
        assert!((pick.set)(2).contains("game.sandbox -> Halo 2"));
        let again = store_at(&dir);
        assert_eq!(crate::setting_defs::game_sandbox(&again), "halo2");
        assert_eq!(p.press(1), Chosen::Nothing, "no such row");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sandbox in force follows the store at boot and on every change.
    #[test]
    fn the_sandbox_follows_each_choice() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch("switch");
        let s = store_at(&dir);
        install_switches(&s);
        assert_eq!(crate::sandbox::get(), "native");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "halo1");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "halo2");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "halo3");
        step(&s, &SANDBOX);
        assert_eq!(crate::sandbox::get(), "native", "wraps");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
