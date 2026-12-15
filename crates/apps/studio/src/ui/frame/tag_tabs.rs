//! A tag's tab row on the Bench (band B of docs/apps/studio/design-standards.md,
//! "The tag document grid"): the view switch at the left (the lenses, a
//! group's own editors standing in for its Tag data tab), and, while the
//! form shows, its one search and **Filter** at the right, then the
//! drawer's buttons on a narrow sheet.
use super::*;
use crate::fields::rich;
use crate::ui::tags as sheet;

/// The search's least and most width on the view row, before its menu.
const SEARCH: (f32, f32) = (120.0, 320.0);

impl Studio {
    /// The view row under the head's rule: the view switch at the left
    /// (the lenses, a group's own editors standing in for its Tag data tab),
    /// and, while the form shows, its one search and **Filter** at the
    /// right, then the drawer's buttons on a narrow sheet. With
    /// too little room for the search the sheet draws it above the rows.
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
    ) {
        let row = theme::control_h();
        let y = y0 + ((HEAD_ROW - row) * 0.5).round();
        let gap = ui.clone_style().item_spacing()[0];
        let form = form_lens(&l.address, &l.lens);
        let st = &mut self.tags;
        st.panel.follow(app);
        let shown_tab = rich::tab(key.group, &st.panel.settings.tab);
        let views = views(&l.address, key.group);
        let labels: Vec<&str> = views.iter().map(|v| v.label.as_str()).collect();
        let on = views
            .iter()
            .position(|v| v.lens == l.lens && v.tab.is_none_or(|t| t == shown_tab))
            .unwrap_or(0);
        // A narrow page has no aside: its parts are buttons with counts that
        // open the drawer (`tags::drawer`).
        let drawer = (form && width < sheet::WIDE && id.is_some()).then(|| sheet::drawer::counts(app, st, &Address::tag(key), id));
        // The side panel's fold is on the panel's own top edge
        // (`tags::aside_head`), not on this row.
        let aside_w = drawer.as_ref().map_or(0.0, |labels| sheet::drawer::width(ui, labels) + gap);
        let filter_w = controls::menu_width(ui, &sheet::filter_label(&st.panel.settings));
        let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
        let tabs_w = if labels.len() < 2 { 0.0 } else { controls::segmented_width(ui, &owned) };
        let picker_w = if labels.len() < 2 { 0.0 } else { theme::menu_button_width(ui, labels[on], false) };
        let search = form
            && id.is_some()
            && width - aside_w - tabs_w.min(picker_w) - gap >= SEARCH.0 + filter_w;
        let views_room = if search {
            width - aside_w - SEARCH.0 - filter_w - gap
        } else {
            width - aside_w
        };
        let views_w = if tabs_w <= views_room { tabs_w } else { picker_w.min(views_room) };
        ui.set_cursor_pos([x0, y]);
        if let Some(i) = view_switch(ui, &labels, on, views_room) {
            let v = &views[i];
            if let Some(tab) = v.tab {
                let mut settings = st.panel.settings.clone();
                settings.tab = tab.to_owned();
                st.panel.set_settings(settings);
            }
            if let Some(c) = app.frame.chain.cursor
                && let Some(link) = app.frame.chain.links.get_mut(c)
            {
                link.lens = v.lens.to_owned();
            }
        }
        if search && let Some(id) = id {
            // Cmd+F and the Edit menu reach the form's search here too.
            crate::ui::interact::panel(ui, crate::ui::interact::Panel::TagData);
            let room = width - aside_w - views_w - gap;
            let search_w = room.min(SEARCH.1 + filter_w);
            ui.set_cursor_pos([x0 + width - aside_w - search_w, y]);
            sheet::search_row(ui, st, id, search_w);
        }
        st.panel.store(app);
        st.in_head = search;
        if let Some(labels) = &drawer {
            ui.set_cursor_pos([x0 + width - aside_w + gap, y]);
            sheet::drawer::buttons(ui, app, labels);
        }
    }
}

/// Whether `lens` of `a` shows the tag's field form (`tags::fields`): a
/// Tag data tab, or a primary lens that has no editor of its own.
fn form_lens(a: &Address, lens: &str) -> bool {
    matches!(a, Address::Tag { .. }) && (lens == "data" || (lens == "primary" && !own_primary(a)))
}

/// One choice of the view switch: a lens, and the group's tag view when
/// the lens is the form and the group has views of its own.
struct View {
    lens: &'static str,
    tab: Option<&'static str>,
    label: String,
}

/// The view switch's choices: the lenses in order, the form's lens taking
/// one choice per tab of a group with tag views (`fields::rich`): the
/// form under the lens's own name, each view as its editor (a shader's
/// is its **Program**), so no word repeats.
fn views(a: &Address, group: map::FourCC) -> Vec<View> {
    let tabs = rich::tabs(group);
    let mut out = Vec::new();
    for (lens, label) in lenses(a) {
        if tabs.len() < 2 || !form_lens(a, lens) {
            out.push(View { lens, tab: None, label: label.to_owned() });
            continue;
        }
        for t in &tabs {
            let label = match t.id {
                rich::DATA_TAB => label.to_owned(),
                _ if t.label == "Shader" => "Program".to_owned(),
                _ => format!("{} editor", t.label),
            };
            out.push(View { lens, tab: Some(t.id), label });
        }
    }
    out
}

/// The view switch in `room`: segmented while every choice fits, else one
/// picker naming the choice on. The index picked.
fn view_switch(ui: &Ui, labels: &[&str], on: usize, room: f32) -> Option<usize> {
    if labels.len() < 2 {
        return None;
    }
    let owned: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    if controls::segmented_width(ui, &owned) <= room {
        // The first tab's text stands on the grid's edge, its hover fill
        // and underline in the inset left of it, as the path bar's crumbs.
        let [x, y] = ui.cursor_pos();
        ui.set_cursor_pos([x - theme::space().bar_control_pad, y]);
        return controls::segmented(ui, labels, "lens", on);
    }
    let current = controls::fit_text(ui, labels[on], (room - 34.0).max(0.0));
    let _picker = controls::menu(ui, &current, "lens", "View")?;
    labels.iter().enumerate().find_map(|(i, label)| {
        ui.selectable_config(label).selected(i == on).build().then_some(i)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_with_tag_views_shows_them_in_the_view_switch() {
        let shader = tags::repo::TagKey::new(crate::app::shader::SHAD, r"shaders\test");
        let a = Address::tag(&shader);
        let words: Vec<String> = views(&a, shader.group).into_iter().map(|v| v.label).collect();
        assert_eq!(words[..2], ["Tag data", "Program"], "{words:?}");
        assert!(words.contains(&"Bytes".to_owned()));
        // A weapon has the Model view: its editor follows the form.
        let weap = tags::repo::TagKey::new(map::FourCC(*b"weap"), r"objects\test\blaster");
        let a = Address::tag(&weap);
        let shown: Vec<String> = views(&a, weap.group).into_iter().map(|v| v.label).collect();
        assert_eq!(shown, ["Tag data", "Model editor", "VR poses", "Bytes", "Live", "Changes"]);
        // A group with no views: the lenses as they are.
        let proj = tags::repo::TagKey::new(map::FourCC(*b"proj"), r"objects\test\bolt");
        let a = Address::tag(&proj);
        let lenses: Vec<&str> = lenses(&a).into_iter().map(|(_, label)| label).collect();
        let shown: Vec<String> = views(&a, proj.group).into_iter().map(|v| v.label).collect();
        assert_eq!(shown, lenses);
        assert!(form_lens(&a, "primary"));
        assert!(!form_lens(&a, "bytes"));
    }
}
