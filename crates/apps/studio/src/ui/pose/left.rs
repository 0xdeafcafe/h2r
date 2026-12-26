//! The left column: the Character card, pinned, then the **Bones** and
//! **Poses** tabs, each a stack of cards (`controls::card`).

use super::*;

/// The column: the Character card, the tabs, the tab shown.
pub(super) fn left_column(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    character_card(ui, app, c);
    let names: Vec<&str> = LeftTab::ALL.iter().map(|t| t.label()).collect();
    let at = LeftTab::ALL.iter().position(|t| *t == app.pose.panels.left).unwrap_or(0);
    if let Some(i) = controls::section_tabs(ui, "pose-left-tabs", &names, at) {
        app.pose.panels.left = LeftTab::ALL[i];
    }
    let tab = app.pose.panels.left;
    left_tab(ui, app, st, c, tab);
}

/// One of the left column's tabs.
pub(super) fn left_tab(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character, tab: LeftTab) {
    match tab {
        LeftTab::Bones => bones(ui, app, st, c),
        LeftTab::Poses => poses(ui, app, st),
    }
}

/// The character on the page: its name, kind, map and bones, and
/// **Change...**.
pub(super) fn character_card(ui: &Ui, app: &mut App, c: &pose::Character) {
    use controls::drawer::Act;
    let acts = [Act::button("Change\u{2026}", "pose-change", ButtonKind::Ghost).tip("Pick another character of any map")];
    let name = short_name(&c.name).to_owned();
    let head = controls::CardHead::new(&name).acts(&acts);
    let bones = app.pose_nodes().map_or(0, <[_]>::len);
    // One of the picker's groups, singular: "Biped".
    let kind = pose::group_label(&c.group).trim_end_matches('s').to_owned();
    let map = c.map.clone().unwrap_or_else(|| "\u{2014}".to_owned());
    let pressed = controls::card(ui, "##pose-character-card", head, || {
        let column = controls::field_column(ui, &[("Kind", ""), ("Map", ""), ("Bones", "")]);
        controls::fact_row(ui, "Kind", "", &kind, column, None);
        controls::fact_row(ui, "Map", "", &map, column, None);
        controls::fact_row(ui, "Bones", "", &bones.to_string(), column, None);
        if ui.is_item_hovered() {
            ui.set_tooltip(&c.name);
        }
    });
    if pressed.is_some() {
        app.pose_open_picker();
    }
}

/// The Bones tab: the skeleton (the Animation window's tree, searchable
/// and foldable) and the face, a card each.
pub(super) fn bones(ui: &Ui, app: &mut App, st: &mut PoseUi, c: &pose::Character) {
    let selected = app.pose.selected;
    let brows = c.group == "bipd" && app.pose_brows().is_ok_and(|b| !b.is_empty());
    if let Ok(doc) = app.anim_doc(c.doc) {
        // A bone picked on the stage shows in the list once.
        if let Some(n) = selected
            && st.revealed != Some(n)
        {
            st.skeleton.reveal(doc, n);
            st.revealed = Some(n);
        }
        let rows = st.skeleton.rows(doc);
        // The card takes the column's height left but the Face card's
        // (as it was last drawn, and the gap above it), and the tree fills
        // the card, so the column does not scroll.
        let below = if has_mouth(c, st) || brows { st.face_h } else { 0.0 };
        let mut picked = None;
        let count = doc.nodes().len();
        let head = controls::CardHead::new("Skeleton").count(count);
        controls::card_filling_above(ui, "##pose-bones-card", head, below, || {
            theme::fixed_pane(ui, "##pose-skeleton", [0.0, 0.0], || {
                picked = st.skeleton.panel(ui, doc, &rows, selected.unwrap_or(usize::MAX));
            });
        });
        if let Some(n) = picked {
            app.pose.selected = Some(n);
            st.revealed = Some(n);
        }
    }
    if !has_mouth(c, st) && !brows {
        st.face_h = 0.0;
        return;
    }
    let mut open = st.face_open;
    controls::card(ui, "##pose-face-card", controls::CardHead::new("Face").fold(&mut open), || face(ui, app, st, c));
    st.face_h = ui.item_rect_size()[1] + controls::card::card_gap();
    st.face_open = open;
}

/// Whether the character has a mouth to move: a biped whose graph has a
/// talk overlay or whose skeleton has a jaw bone. One with neither and no
/// brow bones has no Face card.
fn has_mouth(c: &pose::Character, st: &PoseUi) -> bool {
    let drive = st.picture.as_ref().and_then(|p| p.1.as_ref().ok()).map(|f| &f.drive);
    c.group == "bipd" && matches!(drive, Some(Drive::Talk | Drive::Overlay | Drive::Jaw(_)))
}

/// The Poses tab: the saved poses, a card with the name to save under,
/// and under it the card that saves the pose as an animation.
pub(super) fn poses(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let saved = app.pose_presets().map_or(0, <[_]>::len);
    let mut head = controls::CardHead::new("Saved poses");
    if saved > 0 {
        head = head.count(saved);
    }
    controls::card_filling_above(ui, "##pose-presets-card", head, st.clip_h, || presets(ui, app, st));
    let mut open = st.clip_open;
    controls::card(ui, "##pose-clip-card", controls::CardHead::new("Save as animation").fold(&mut open), || clip_form(ui, app, &mut st.clip));
    st.clip_h = ui.item_rect_size()[1] + controls::card::card_gap();
    st.clip_open = open;
}

/// A name and **Save**, then a row per pose that applies it.
pub(super) fn presets(ui: &Ui, app: &mut App, st: &mut PoseUi) {
    let width = ui.content_region_avail()[0];
    let save_w = theme::action_width(ui, "Save", theme::ButtonKind::Secondary);
    ui.set_next_item_width((width - save_w - ui.clone_style().item_spacing()[0]).max(60.0));
    if std::mem::take(&mut app.pose.panels.save_asked) {
        ui.set_keyboard_focus_here();
    }
    ui.input_text("##pose-preset-name", &mut st.preset_name).hint("Name this pose").build();
    ui.same_line();
    let off = st.preset_name.trim().is_empty().then_some("Name the pose first");
    if controls::action_off(ui, "Save", "pose-preset-save", off) {
        let name = st.preset_name.clone();
        let r = app.pose_preset_save(&name).map(|p| format!("Saved {}: {} bones", p.name, p.nodes.len()));
        said(app, r);
    }
    ui.set_item_tooltip(keys::tip("Keep the posed bones by bone name, for any character", "save"));
    let list = match app.pose_presets() {
        Ok(list) => list.to_vec(),
        Err(why) => {
            crate::ui::states::empty(ui, &why);
            return;
        }
    };
    if list.is_empty() {
        crate::ui::states::empty(ui, "No poses saved yet: pose the character, name it and press \u{2318}S");
        return;
    }
    let mut apply = None;
    theme::fixed_pane(ui, "##pose-presets", [0.0, 0.0], || {
        let inner = ui.content_region_avail()[0];
        for p in &list {
            let item = controls::MenuItem::new((), format!("pose-preset-{}", p.name), icon::BOOKMARK, p.name.clone(), format!("{} bones \u{b7} made on {}", p.nodes.len(), short_name(&p.from)));
            if controls::rich_row(ui, &item, inner) {
                apply = Some(p.name.clone());
            }
        }
    });
    if let Some(name) = apply {
        let r = app.pose_preset_apply(&name).map(|(n, missing)| {
            if missing.is_empty() {
                format!("Applied {name}: {n} bones")
            } else {
                format!("Applied {name}: {n} bones; this skeleton lacks {}", missing.join(", "))
            }
        });
        said(app, r);
    }
}
