//! Why an object is or is not drawn, for the last sealed frame
//! (`render.object`, docs/extensions/agent/agent-api-render-checks.md,
//! "render.object"). The gather notes what the view's object walk did to the
//! objects it considered ([`note_gather`]); the object stage notes what it
//! did with each object the gather listed ([`note_draw`]). A frame opens a
//! fresh page ([`begin`]) and seals it with its scene ([`seal`]); readers see
//! sealed pages only.

use std::collections::BTreeMap;
use std::sync::Mutex;

pub use scene_extract::visibility::ObjectFacts as GatherFacts;
pub use scene_extract::visibility::objects::{Rejected, Rejection};

/// What the object stage did with one object of the gather, one note per
/// model it made records for.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawNote {
    /// The stage leaves the object to another owner: the first-person
    /// owner's own body, or an object Forge's controls parked.
    Excluded(&'static str),
    /// The walk made no records, for this cause
    /// ([`crate::native_scene_lists::NoRecords::sentence`]).
    NoRecords(String),
    /// The pose or model extraction was refused, with `kind` (`dirty_pose`,
    /// `function_overlay`, `refused`) and the text.
    Refused { kind: &'static str, why: String },
    /// The model has no coverage in the mounted models: not resident.
    NotResident { model: u32 },
    /// The scene builder refused the instance.
    InstanceRefused { model: u32, why: String },
    /// An instance went into the scene.
    Instanced(Instanced),
}

/// An instance's parts, as the stage counted them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instanced {
    pub model: u32,
    pub sections: u32,
    /// Parts the records named.
    pub parts: u32,
    /// Parts pushed into the opaque pass (layer 3).
    pub opaque: u32,
    /// Items pushed for the other layers an object stage draws.
    pub items: u32,
    /// Part layers another stage draws (lights, shadows, structure-only).
    pub elsewhere: u32,
    /// Parts the stage dropped, each with its cause (at most [`SKIPS`]).
    pub skipped: Vec<String>,
    /// The parts it dropped past that.
    pub skipped_more: u32,
}

/// The most skipped parts one instance names.
pub const SKIPS: usize = 8;

impl Instanced {
    /// Notes a dropped part, naming its cause for the first [`SKIPS`].
    pub fn skip(&mut self, why: impl FnOnce() -> String) {
        if self.skipped.len() < SKIPS {
            self.skipped.push(why());
        } else {
            self.skipped_more += 1;
        }
    }

    /// Why the instance has no part in the scene, when it has none.
    pub fn no_parts(&self) -> Option<String> {
        if self.opaque > 0 {
            return None;
        }
        let mut why = if self.sections == 0 {
            "the model's records have no sections".to_owned()
        } else if self.parts == 0 {
            format!("{} section(s) with no parts at this level of detail", self.sections)
        } else if self.items > 0 {
            format!(
                "no layer-3 part: its {} part(s) draw only in other layers ({} items)",
                self.parts, self.items
            )
        } else if self.elsewhere == self.parts {
            format!("its {} part(s) draw only in layers another stage owns (lights, shadows, structure)", self.parts)
        } else {
            format!("none of its {} part(s) took a pass", self.parts)
        };
        if !self.skipped.is_empty() {
            why.push_str(&format!("; dropped: {}", self.skipped.join("; ")));
            if self.skipped_more > 0 {
                why.push_str(&format!(" (and {} more)", self.skipped_more));
            }
        }
        Some(why)
    }
}

/// What the gather did for one view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GatherNote {
    pub facts: GatherFacts,
    /// The objects the clusters referenced and the view did not list,
    /// ascending by handle.
    pub rejected: Vec<Rejection>,
}

/// One view's page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewPage {
    pub gather: Option<GatherNote>,
    pub draws: BTreeMap<u32, Vec<DrawNote>>,
}

/// A frame's pages, by view key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub views: BTreeMap<String, ViewPage>,
}

#[derive(Default)]
struct Ledger {
    building: Page,
    sealed: Option<(frame_scene::SceneId, Page)>,
}

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger { building: Page { views: BTreeMap::new() }, sealed: None });

fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(|e| e.into_inner())
}

/// A new frame: the page being built starts empty.
pub fn begin() {
    ledger().building = Page::default();
}

/// A view's gather ran: `rejected` ascending by handle.
pub fn note_gather(view: &str, note: GatherNote) {
    ledger().building.views.entry(view.to_owned()).or_default().gather = Some(note);
}

/// The object stage's note for `handle` in `view`.
pub fn note_draw(view: &str, handle: u32, note: DrawNote) {
    ledger().building.views.entry(view.to_owned()).or_default().draws.entry(handle).or_default().push(note);
}

/// The frame sealed as scene `id`: its page is the one readers see.
pub fn seal(id: frame_scene::SceneId) {
    let mut l = ledger();
    let page = std::mem::take(&mut l.building);
    l.sealed = Some((id, page));
}

/// A map change or a reset: nothing sealed remains.
pub fn clear() {
    let mut l = ledger();
    l.building = Page::default();
    l.sealed = None;
}

/// The sealed frame's page and its scene id.
pub fn sealed() -> Option<(frame_scene::SceneId, Page)> {
    ledger().sealed.clone()
}

/// The reason an instance with no parts has none, for the scene dump: the
/// note of `handle` in `view` that made an instance without a layer-3 part.
pub fn no_parts_reason(page: &Page, view: &str, handle: u32) -> Option<String> {
    let notes = page.views.get(view)?.draws.get(&handle)?;
    notes.iter().find_map(|n| match n {
        DrawNote::Instanced(i) => i.no_parts(),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(frame: u64) -> frame_scene::SceneId {
        frame_scene::SceneId { map_epoch: 1, frame, tick: 3 }
    }

    #[test]
    fn readers_see_the_sealed_page_not_the_one_being_built() {
        clear();
        begin();
        note_draw("game:0:0", 7, DrawNote::Excluded("first-person owner"));
        assert!(sealed().is_none());
        seal(id(1));
        begin();
        note_draw("game:0:0", 8, DrawNote::Excluded("parked"));
        let (at, page) = sealed().unwrap();
        assert_eq!(at, id(1));
        assert!(page.views["game:0:0"].draws.contains_key(&7));
        assert!(!page.views["game:0:0"].draws.contains_key(&8));
        clear();
    }

    #[test]
    fn an_instance_says_why_it_has_no_opaque_part() {
        let mut i = Instanced { model: 1, sections: 2, parts: 3, items: 3, ..Default::default() };
        assert!(i.no_parts().unwrap().contains("only in other layers"));
        i.opaque = 1;
        assert_eq!(i.no_parts(), None);
        let mut none = Instanced { model: 1, sections: 1, ..Default::default() };
        none.skip(|| "section 0 part 2 has no layer-3 program".into());
        let why = none.no_parts().unwrap();
        assert!(why.contains("no parts at this level of detail"), "{why}");
        assert!(why.contains("dropped: section 0 part 2 has no layer-3 program"), "{why}");
        let mut many = Instanced { model: 1, sections: 1, parts: 1, ..Default::default() };
        for n in 0..SKIPS + 2 {
            many.skip(|| format!("p{n}"));
        }
        assert_eq!((many.skipped.len(), many.skipped_more), (SKIPS, 2));
        assert!(many.no_parts().unwrap().contains("(and 2 more)"));
    }

    #[test]
    fn the_dump_reason_comes_from_the_views_instance_note() {
        clear();
        begin();
        note_draw("game:0:0", 9, DrawNote::Instanced(Instanced { model: 4, sections: 1, ..Default::default() }));
        note_draw("game:0:0", 10, DrawNote::Instanced(Instanced { model: 4, sections: 1, parts: 1, opaque: 1, ..Default::default() }));
        seal(id(2));
        let (_, page) = sealed().unwrap();
        assert!(no_parts_reason(&page, "game:0:0", 9).is_some());
        assert_eq!(no_parts_reason(&page, "game:0:0", 10), None);
        assert_eq!(no_parts_reason(&page, "game:0:1", 9), None);
        clear();
    }
}
