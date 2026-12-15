//! Here's share of the window, by what is in front of the Bench
//! (docs/apps/studio/frame.md, "The window"). The share follows the class
//! of the front link; a share the user set (the divider, the backtick key,
//! `chain.layout {here}`) beats it, per class, until Workspace's Reset
//! layout clears it.

use serde_json::{Value, json};

use super::App;
use super::frame::{Link, NodeType, Split};
use super::graph::Address;

/// Narrowest the Bench goes, points.
pub const BENCH_MIN: f32 = 360.0;
/// Narrowest Here goes before it is hidden, points.
pub const HERE_MIN: f32 = 260.0;

/// What is in front of the Bench, for its share of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchClass {
    /// The viewport is the editor: Here, a placement, the level's scenario
    /// or structure, a brush, a cinematic.
    World,
    /// A form: a tag with no editor of its own, text, the Fields, Bytes,
    /// Live and Patches lenses of any tag.
    Form,
    /// The bench has its own picture: bitmap, material, model, sound,
    /// animation, HUD, screen, a package, the game.
    Editor,
}

impl BenchClass {
    pub const ALL: [BenchClass; 3] = [BenchClass::World, BenchClass::Form, BenchClass::Editor];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn key(self) -> &'static str {
        match self {
            BenchClass::World => "world",
            BenchClass::Form => "form",
            BenchClass::Editor => "editor",
        }
    }

    /// The class of the link in front; `None` is Here alone.
    pub fn of(front: Option<&Link>) -> BenchClass {
        let Some(link) = front else {
            return BenchClass::World;
        };
        let t = NodeType::of(&link.address);
        let tag = matches!(link.address, Address::Tag { .. });
        // A level in a tag lens is a form; in any other (its own view, a
        // tool's name) the viewport is the editor.
        let form_lens = super::frame::TAG_LENSES.contains(&link.lens.as_str());
        if t == NodeType::LEVEL || t == NodeType::PLACEMENT || t == NodeType::CINEMATIC || t == NodeType::BRUSH {
            return if tag && form_lens { BenchClass::Form } else { BenchClass::World };
        }
        // The Fields, Bytes, Live and Patches lenses of any tag are a form.
        if tag && matches!(link.lens.as_str(), "fields" | "bytes" | "live" | "patches") {
            return BenchClass::Form;
        }
        if let Address::Tag { key, .. } = &link.address
            && key.group.0 == *b"unic"
        {
            return BenchClass::Form;
        }
        if matches!(&link.address, Address::Other { kind, .. } if kind == "text" || kind == "font") {
            return BenchClass::Form;
        }
        if t == NodeType::TAG
            || t == NodeType::EFFECT
            || t == NodeType::LIGHT
            || t == NodeType::RAW
            || (!tag && t == NodeType::GAME && link.lens != "primary")
        {
            return BenchClass::Form;
        }
        BenchClass::Editor
    }

    /// The share the class has when the user has not set one.
    pub fn default_split(self) -> Split {
        match self {
            BenchClass::World => Split::Wide,
            BenchClass::Form => Split::Half,
            BenchClass::Editor => Split::Narrow,
        }
    }
}

/// The user's own share per class; unset slots follow the class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BenchShare {
    pub user: [Option<Split>; 3],
}

impl BenchShare {
    pub fn get(&self, class: BenchClass) -> Option<Split> {
        self.user[class.index()]
    }

    /// `{"world": 75, "form": 50, "editor": 20}` with only the set slots.
    pub fn json(&self) -> Value {
        let mut map = serde_json::Map::new();
        for class in BenchClass::ALL {
            if let Some(split) = self.get(class) {
                map.insert(class.key().to_owned(), json!(split.percent()));
            }
        }
        Value::Object(map)
    }

    /// Read what [`Self::json`] wrote; a bare number (an older file) sets
    /// the World slot.
    pub fn from_json(value: &Value) -> BenchShare {
        let mut share = BenchShare::default();
        if let Some(split) = value.as_u64().and_then(Split::from_percent) {
            share.user[BenchClass::World.index()] = Some(split);
        }
        for class in BenchClass::ALL {
            if let Some(split) = value[class.key()].as_u64().and_then(Split::from_percent) {
                share.user[class.index()] = Some(split);
            }
        }
        share
    }
}

/// The class of what is in front of the app's Bench.
pub fn class(app: &App) -> BenchClass {
    BenchClass::of(app.frame.chain.current())
}

/// The share now: the user's for the class in front, else the class's.
pub fn split(app: &App) -> Split {
    let class = class(app);
    app.bench_share.get(class).unwrap_or_else(|| class.default_split())
}

/// `"user"` when the share in force was set by hand, else `"kind"`.
pub fn by(app: &App) -> &'static str {
    if app.bench_share.get(class(app)).is_some() { "user" } else { "kind" }
}

/// A divider drag or click, the backtick key or `chain.layout`: the slot of
/// the class in front only.
pub fn set_user(app: &mut App, split: Split) {
    let class = class(app);
    app.bench_share.user[class.index()] = Some(split);
    // A share asked for shows the World beside a tag again (the switch unset).
    app.frame.world_beside = None;
    // The side panel's width follows the window again.
    app.frame.docks.iter_mut().for_each(crate::app::dock::Dock::follow_window);
    // A share asked for takes the Map home's tool panel off its dragged width.
    if class == BenchClass::World {
        app.frame.widths.map_panel = None;
        app.frame.widths.map_panel_collapsed = false;
    }
}

/// View → Layout → Reset layout: every class follows what is in front again.
pub fn reset(app: &mut App) {
    app.bench_share = BenchShare::default();
}

/// Here's and the Bench's width out of `total` (the gap between them
/// taken off already) at `percent`, with the floors: the Bench is at least
/// [`BENCH_MIN`], and Here at least [`HERE_MIN`] or none (`0`). A window too
/// narrow for both floors keeps the share.
pub fn widths(total: f32, percent: u32) -> (f32, f32) {
    let here = (total * percent as f32 / 100.0).round();
    if total < BENCH_MIN + HERE_MIN {
        return (here, total - here);
    }
    let here = here.min(total - BENCH_MIN);
    if here < HERE_MIN { (0.0, total) } else { (here, total - here) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::Scope;

    fn link(address: &str, lens: &str) -> Link {
        Link { address: Address::parse(address).unwrap(), lens: lens.into(), selection: None, scope: Scope::Everywhere }
    }

    #[test]
    fn the_class_follows_what_is_in_front() {
        use BenchClass::*;
        assert_eq!(BenchClass::of(None), World);
        for (address, lens, class) in [
            ("tag:scnr:levels\\a\\a", "primary", World),
            ("tag:scnr:levels\\a\\a", "fields", Form),
            ("tag:scnr:levels\\a\\a", "light", World),
            ("tag:scnr:levels\\a\\a", "playtest", World),
            ("tag:sbsp:levels\\a\\a", "primary", World),
            ("place:a/crates/1", "primary", World),
            ("tag:weap:objects\\w", "primary", Form),
            ("tag:effe:fx\\e", "primary", Form),
            ("tag:unic:ui\\u", "primary", Form),
            ("tag:bitm:objects\\p", "primary", Editor),
            ("tag:bitm:objects\\p", "bytes", Form),
            ("tag:shad:objects\\s", "primary", Editor),
            ("tag:snd!:sound\\s", "primary", Editor),
            ("tag:nhdt:ui\\h", "primary", Editor),
            ("pkg:kit", "primary", Editor),
        ] {
            assert_eq!(BenchClass::of(Some(&link(address, lens))), class, "{address} {lens}");
        }
    }

    #[test]
    fn the_floors_keep_the_bench_whole_and_hide_a_thin_here() {
        assert_eq!(widths(1440.0, 75), (1080.0, 360.0));
        assert_eq!(widths(1440.0, 50), (720.0, 720.0));
        assert_eq!(widths(1440.0, 20), (288.0, 1152.0));
        assert_eq!(widths(1200.0, 20), (0.0, 1200.0));
        // 75 % of 1200 would leave the bench 300.
        assert_eq!(widths(1200.0, 75), (840.0, 360.0));
        // Too narrow for both floors: the share stands.
        assert_eq!(widths(500.0, 50), (250.0, 250.0));
    }

    #[test]
    fn a_users_share_holds_for_its_class_only() {
        let mut app = App::new();
        assert_eq!(split(&app), Split::Wide);
        set_user(&mut app, Split::Half);
        assert_eq!(split(&app), Split::Half);
        assert_eq!(by(&app), "user");
        app.frame.chain.hop(link("tag:bitm:objects\\p", "primary"));
        assert_eq!((split(&app), by(&app)), (Split::Narrow, "kind"));
        reset(&mut app);
        assert_eq!(split(&app), Split::Narrow);
    }

    #[test]
    fn the_session_keeps_only_the_set_slots_and_reads_a_bare_number() {
        let mut share = BenchShare::default();
        share.user[BenchClass::Form.index()] = Some(Split::Wide);
        assert_eq!(share.json(), json!({"form": 75}));
        assert_eq!(BenchShare::from_json(&share.json()), share);
        assert_eq!(BenchShare::from_json(&json!(50)).get(BenchClass::World), Some(Split::Half));
    }
}
