//! The stable view ids, order and marks that tag.view and the numbered
//! shortcuts use. The document bar and Changes pane present these views.
use super::*;
use crate::app::live::Target;

/// What a tab says after its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// Unsaved changes: a `WARN` dot and their count.
    Unsaved(usize),
    /// A game takes the tag's edits: an `OK` dot, `ACTIVITY` while one is
    /// on its way.
    Live { sending: bool },
}

/// The mark of tab `id`: Changes while `unsaved`, Live while `live`.
fn mark(id: &str, unsaved: usize, live: Option<bool>) -> Option<Mark> {
    match id {
        "changes" if unsaved > 0 => Some(Mark::Unsaved(unsaved)),
        "live" => live.map(|sending| Mark::Live { sending }),
        _ => None,
    }
}

/// The tag's tabs as `tag.view` lists them: `{id, label, mark}`, the mark
/// `unsaved` with a count or `live`/`sending`, null for none.
pub(crate) fn tabs_json(a: &Address, unsaved: usize, live: Option<bool>) -> Vec<serde_json::Value> {
    frame::tag_tabs(a)
        .into_iter()
        .map(|(id, label)| {
            let mark = match mark(id, unsaved, live) {
                Some(Mark::Unsaved(n)) => serde_json::json!({"kind": "unsaved", "count": n}),
                Some(Mark::Live { sending: false }) => serde_json::json!({"kind": "live"}),
                Some(Mark::Live { sending: true }) => serde_json::json!({"kind": "sending"}),
                None => serde_json::Value::Null,
            };
            serde_json::json!({"id": id, "label": label, "mark": mark})
        })
        .collect()
}

/// Whether a game takes the tag `id`'s edits now (`Some`), and whether one
/// is on its way to it.
pub(crate) fn live_mark(app: &App, id: Option<map::TagId>) -> Option<bool> {
    if matches!(app.live.target(), Target::Off | Target::Attached { edit: false }) {
        return None;
    }
    let waiting = id.and_then(|id| super::tag_header::issue_of(app, id)) == Some(crate::play::issues::Kind::Waiting);
    Some(waiting)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn tag(group: &[u8; 4]) -> Address {
        Address::tag(&tags::repo::TagKey::new(map::FourCC(*group), r"test\a"))
    }

    /// The API order: the kind tab first, then the four, in order.
    #[test]
    fn every_kind_keeps_its_numbered_views() {
        for (group, first) in [
            (b"snd!", "wave"),
            (b"lsnd", "music"),
            (b"udlg", "lines"),
            (b"bitm", "bitmap"),
            (b"hlmt", "model"),
            (b"shad", "shader"),
            (b"jmad", "animation"),
            (b"scnr", "scenario"),
            (b"sbsp", "scenario"),
            (b"effe", "effect"),
            (b"prt3", "effect"),
            (b"sky ", "sky"),
            (b"nhdt", "hud"),
            (b"wgit", "screen"),
            (b"unic", "strings"),
        ] {
            let a = tag(group);
            let ids: Vec<&str> = frame::tag_tabs(&a).into_iter().map(|(id, _)| id).collect();
            assert_eq!(ids, [first, "data", "bytes", "live", "changes"], "{}", a);
            assert_eq!(frame::default_tab(&a), first);
            // The kind tab is the link's `primary` lens, and back.
            assert_eq!(frame::lens_of(&a, first, None), Some("primary"));
            assert_eq!(frame::tab_of(&a, "primary"), first);
            // The bench's lenses say the same tabs, the kind tab as `primary`.
            let lenses: Vec<&str> = lenses(&a).into_iter().map(|(id, _)| id).collect();
            assert_eq!(lenses, ["primary", "data", "bytes", "live", "changes"], "{}", a);
        }
        // A thing with a model opens on its form, its own view a lens of it.
        for (group, own) in [(b"weap", "weapon"), (b"vehi", "vehicle"), (b"bipd", "biped")] {
            let a = tag(group);
            let ids: Vec<&str> = frame::tag_tabs(&a).into_iter().map(|(id, _)| id).collect();
            assert_eq!(ids, ["data", own, "bytes", "live", "changes"], "{}", a);
            assert_eq!(frame::default_tab(&a), "data");
            assert_eq!(frame::lens_of(&a, own, None), Some("model"));
            assert_eq!((frame::tab_of(&a, "primary"), frame::tab_of(&a, "model")), ("data", own));
            assert!(frame::lens_ok(&a, "model"));
        }
        // A kind with no view of its own opens on Tag data.
        for group in [b"proj", b"coll", b"itmc"] {
            let a = tag(group);
            let ids: Vec<&str> = frame::tag_tabs(&a).into_iter().map(|(id, _)| id).collect();
            assert_eq!(ids, ["data", "bytes", "live", "changes"], "{}", a);
            assert_eq!(frame::default_tab(&a), "data");
            assert_eq!(frame::tab_of(&a, "primary"), "data");
        }
        // A raw resource: Bytes and Changes.
        let raw = Address::Raw("ab12".into());
        let ids: Vec<&str> = frame::tag_tabs(&raw).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["bytes", "changes"]);
    }

    #[test]
    fn a_weapons_views_are_inside_its_kind_tab() {
        let a = tag(b"weap");
        assert_eq!(frame::tab_of(&a, "vr"), "weapon");
        assert_eq!(frame::view_of(&a, "vr").as_deref(), Some("vr_poses"));
        assert_eq!(frame::view_of(&a, "model").as_deref(), Some("overview"));
        assert_eq!(frame::lens_of(&a, "weapon", Some("vr_poses")), Some("vr"));
        assert_eq!(frame::lens_of(&a, "weapon", Some("nope")), None);
        assert_eq!(frame::lens_of(&a, "data", None), Some("data"));
        assert_eq!(frame::lens_of(&a, "wave", None), None);
    }

    #[test]
    fn changes_and_live_carry_the_marks() {
        let a = tag(b"snd!");
        let tabs = tabs_json(&a, 3, Some(false));
        let marks: Vec<&serde_json::Value> = tabs.iter().map(|t| &t["mark"]).collect();
        assert_eq!(marks[4]["kind"], "unsaved");
        assert_eq!(marks[4]["count"], 3);
        assert_eq!(marks[3]["kind"], "live");
        assert!(marks[..3].iter().all(|m| m.is_null()));
        assert!(tabs_json(&a, 0, None).iter().all(|t| t["mark"].is_null()));
        assert_eq!(tabs_json(&a, 0, Some(true))[3]["mark"]["kind"], "sending");
    }
}
