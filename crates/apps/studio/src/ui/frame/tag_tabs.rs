//! A tag's tab row on the Bench, band B of the tag document
//! (docs/apps/studio/design-standards.md, "The tag document grid";
//! docs/apps/studio/tag-editing.md, "Tabs"): underline tabs from the grid's
//! edge, in a fixed order (the kind tab, Tag data, Bytes, Live, Changes,
//! `frame::tag_tabs`), Changes marked while the tag has unsaved changes and
//! Live while a game takes its edits. Only the kinds with a page of their
//! own have it: the Tag screen has a bar (`screens::tag::bar`).
use super::*;
use crate::app::live::Target;
use crate::ui::kit::{tips, touch};
use crate::ui::tags::grid::TABS_H;
use crate::ui::tags::keys;

/// The gap between two tabs' words, and the selected tab's underline.
const TAB_GAP: f32 = theme::GROUP_GAP;
const UNDERLINE: f32 = 2.0;
/// A mark's dot after a tab's words, and the gap before it.
const MARK: f32 = 6.0;
const MARK_GAP: f32 = theme::TIGHT;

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

impl Studio {
    /// The tab row at window-local `[x0, y0]` (`x0` the grid's edge);
    /// `unsaved` is the head's count.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tag_view_row(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        id: Option<map::TagId>,
        [x0, y0]: [f32; 2],
        unsaved: usize,
    ) {
        let [wx, wy] = ui.window_pos();
        let full = ui.window_size()[0];
        let (sx, sy) = (wx + x0, wy + y0);
        {
            let dl = theme::paint();
            dl.add_rect([wx, sy], [wx + full, sy + TABS_H], theme::HEADER).rounding(theme::PANE_R).filled(true).build();
        }
        let tab = frame::tab_of(&l.address, &l.lens);
        let live = live_mark(app, id);
        let mut go: Option<&'static str> = None;
        let text_y = (sy + (TABS_H - ui.text_line_height()) * 0.5).round();
        let mut x = sx;
        for (i, (tab_id, label)) in frame::tag_tabs(&l.address).into_iter().enumerate() {
            let on = tab_id == tab;
            let words = ui.calc_text_size(label)[0];
            let m = mark(tab_id, unsaved, live);
            let count = match m {
                Some(Mark::Unsaved(n)) => n.to_string(),
                _ => String::new(),
            };
            let count_w = if count.is_empty() { 0.0 } else { ui.calc_text_size(&count)[0] + MARK_GAP };
            let mark_w = if m.is_some() { MARK_GAP + MARK + count_w } else { 0.0 };
            let w = words + mark_w;
            // The hit area reaches half a gap either side of the words.
            ui.set_cursor_screen_pos([x - TAB_GAP * 0.5, sy]);
            let key = ["tab_1", "tab_2", "tab_3", "tab_4", "tab_5"].get(i).map_or(tips::Bound::None, |id| keys::bound(id));
            let tip = tips::Tip::new(label, view_does(label)).key(key);
            let hit = touch::touch(ui, &format!("##tag-tab-{tab_id}"), [w + TAB_GAP, TABS_H], &tip);
            let dl = theme::paint();
            dl.add_text([x, text_y], if on || hit.hovered || hit.held { theme::TEXT } else { theme::DIM }, label);
            if let Some(m) = m {
                let c = [x + words + MARK_GAP + MARK * 0.5, sy + TABS_H * 0.5];
                let ink = match m {
                    Mark::Unsaved(_) => theme::WARN,
                    Mark::Live { sending: true } => theme::ACTIVITY,
                    Mark::Live { sending: false } => theme::OK,
                };
                dl.add_circle(c, MARK * 0.5, ink).filled(true).build();
                if !count.is_empty() {
                    dl.add_text([x + words + MARK_GAP + MARK + MARK_GAP, text_y], theme::DIM, &count);
                }
            }
            if on {
                dl.add_rect([x, sy + TABS_H - UNDERLINE], [x + w, sy + TABS_H], theme::ACCENT).filled(true).build();
            }
            hit.ring(ui, &dl, false);
            if hit.clicked && !on {
                go = Some(tab_id);
            }
            x += w + TAB_GAP;
        }
        if let Some(tab) = go
            && let Some(lens) = frame::lens_of(&l.address, tab, None)
        {
            super::tag_header::select_lens(app, lens);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(group: &[u8; 4]) -> Address {
        Address::tag(&tags::repo::TagKey::new(map::FourCC(*group), r"test\a"))
    }

    /// One strip per kind: the kind tab first, then the four, in order.
    #[test]
    fn every_kind_has_its_strip() {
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
