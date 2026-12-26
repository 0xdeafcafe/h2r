//! A tag's tab row on the Bench, band B of the tag document
//! (docs/apps/studio/design-standards.md, "The tag document grid";
//! docs/apps/studio/tag-editing.md, "Tabs"): underline tabs from the grid's
//! edge, in a fixed order (the kind tab, Tag data, Bytes, Live, Changes,
//! `frame::tag_tabs`), Changes marked while the tag has unsaved changes and
//! Live while a game takes its edits; at the right a kind tab's views
//! (a weapon's Overview and VR poses), a narrow page's drawer buttons and
//! the side panel's fold.
use super::*;
use crate::app::live::Target;
use crate::ui::tags as sheet;
use crate::ui::tags::grid::{GAP, TABS_H};
use crate::ui::tags::keys;

/// The gap between two tabs' words, and the selected tab's underline.
const TAB_GAP: f32 = theme::GROUP_GAP;
const UNDERLINE: f32 = 2.0;
/// A mark's dot after a tab's words, and the gap before it.
const MARK: f32 = 6.0;
const MARK_GAP: f32 = theme::TIGHT;
/// The side panel's fold at the row's right end.
const FOLD: f32 = 26.0;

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
    /// The tab row at window-local `[x0, y0]` (`x0` the grid's edge),
    /// `width` between the edges; `unsaved` is the head's count.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tag_view_row(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        key: &tags::repo::TagKey,
        id: Option<map::TagId>,
        [x0, y0]: [f32; 2],
        width: f32,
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
        let kind = frame::kind_tab_of(&l.address);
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
            let clicked = ui.invisible_button(format!("##tag-tab-{tab_id}"), [w + TAB_GAP, TABS_H]);
            let hot = ui.is_item_hovered();
            if i < 5 {
                ui.set_item_tooltip(keys::tip(label, &format!("tab_{}", i + 1)));
            }
            let dl = theme::paint();
            dl.add_text([x, text_y], if on || hot { theme::TEXT } else { theme::DIM }, label);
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
            if clicked && !on {
                go = Some(tab_id);
            }
            x += w + TAB_GAP;
        }
        if let Some(tab) = go
            && let Some(lens) = frame::lens_of(&l.address, tab, None)
        {
            super::tag_header::select_lens(app, lens);
        }

        // The right end: the fold, then (leftwards) the drawer's buttons on a
        // narrow page and a kind tab's views.
        let row = theme::control_h();
        let control_y = (sy + (TABS_H - row) * 0.5).round();
        let mut right = sx + width;
        ui.set_cursor_screen_pos([right - FOLD, (sy + (TABS_H - FOLD) * 0.5).round()]);
        let folded = app.frame.aside_folded;
        let (dir, words) = if folded { (theme::Chevron::Left, "Show the side panel") } else { (theme::Chevron::Right, "Fold the side panel") };
        if theme::chevron_button(ui, "tag-aside-toggle", &keys::tip(words, "aside"), dir) {
            app.frame.aside_folded = !folded;
        }
        right -= FOLD + GAP;
        let st = &mut self.tags;
        let form = tab == "data" || (tab != "bytes" && tab != "live" && tab != "changes" && kind.is_some_and(|k| k.rich.is_some()));
        let drawer = (form && width < sheet::layout::MEDIUM_FROM && id.is_some()).then(|| sheet::drawer::counts(app, st, &Address::tag(key)));
        if let Some(labels) = &drawer {
            // The words where they stand clear of the tabs, else the icons.
            let tabs_end = x - TAB_GAP * 0.5 + GAP;
            let icons = right - sheet::drawer::width(ui, labels, false) < tabs_end;
            right -= sheet::drawer::width(ui, labels, icons);
            ui.set_cursor_screen_pos([right, control_y]);
            sheet::drawer::buttons(ui, app, labels, icons, key.group.0 == *b"snd!");
            right -= GAP;
        }
        if let Some(k) = kind.filter(|k| tab == k.id && !k.views.is_empty()) {
            let labels: Vec<&str> = k.views.iter().map(|(_, label)| *label).collect();
            let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
            let w = controls::segmented_width(ui, &owned);
            let on = k.views.iter().position(|(lens, _)| *lens == l.lens).unwrap_or(0);
            if right - w > x {
                ui.set_cursor_screen_pos([right - w, control_y]);
                if let Some(i) = controls::segmented(ui, &labels, "tag-views", on) {
                    super::tag_header::select_lens(app, k.views[i].0);
                }
            }
        }
        // The page's tabs are drawn here: the sheet leaves out its own.
        st.in_head = true;
        let _ = key;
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
