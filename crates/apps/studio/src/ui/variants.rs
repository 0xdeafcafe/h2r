//! The game variant tool's windows: the saved and built-in variants (the
//! outliner's place), the open variant's settings pages (the centre) and
//! its actions, findings and changes from the defaults (the inspector).
//! Everything goes back to [`App`] as [`Action`]s.
//!
//! The variants are painted rows, the settings pages are one row of tabs
//! with one page under it, a setting is the control its kind asks for (a
//! switch, a bar over its span, segments for a short choice, a list for
//! a long one) and the commands are icons.

use crate::ui::controls::{self, Mark, ToolItem};
use std::path::PathBuf;

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use variants::ext;
use variants::ext_weapons;
use variants::panel::{Origin, OptionKind, OptionView, ScriptView, script_view, strip_icon};
use variants::record::{self, Kind};
use variants::{GameType, GameVariant, SettingId, VariantEditor};

use crate::app::{Action, App, rules_edit};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, Fonts, ValueBar, icon};

/// Which script a record names, and the editor's open script it may be:
/// what [`VariantsUi::script`] is looked up for.
type ScriptKey = ([u8; 8], Option<String>);

/// The variant tool's own UI state.
pub struct VariantsUi {
    /// The script the open record names, found once per record and script
    /// editor state rather than compiled every frame.
    script: Option<(ScriptKey, Option<rules::Ir>)>,
    /// The game type "New" makes.
    pub new_type: GameType,
    /// The name a copy of the open built-in gets.
    copy_name: String,
    /// The origin `copy_name` was filled for.
    copy_for: Option<Origin>,
    /// Pasted portable variant text.
    import_text: String,
    /// The map variants on this machine a variant may suggest, read when
    /// the "Suggest map variants" section opens (and by its Refresh).
    suggestable: Option<Vec<forge::files::variants::Suggestable>>,
    /// The ids of the ones ticked, in the order ticked: what Export writes
    /// as the file's `maps` (the open variant changing clears them).
    suggest: Vec<String>,
    /// The variant the ticks were made for.
    suggest_for: Option<Origin>,
    /// Open only the settings pages whose title contains this, once (the
    /// headless screenshots' `--page`).
    pub only_page: Option<String>,
    /// The settings page shown, an index into the open type's pages.
    page: usize,
}

impl Default for VariantsUi {
    fn default() -> Self {
        Self {
            script: None,
            new_type: GameType::Slayer,
            copy_name: String::new(),
            copy_for: None,
            import_text: String::new(),
            suggestable: None,
            suggest: Vec::new(),
            suggest_for: None,
            only_page: None,
            page: 0,
        }
    }
}

impl VariantsUi {
    /// The script `prefix` names, as [`rules_edit::find_script`] finds it,
    /// looked up again only when the prefix or the script editor's
    /// analysed script changes.
    fn script_for(&mut self, app: &App, prefix: [u8; 8]) -> Option<&rules::Ir> {
        let editor_hash = app
            .rules
            .analysis
            .check
            .as_ref()
            .and_then(|c| c.hash.clone());
        let key = (prefix, editor_hash);
        if self.script.as_ref().is_none_or(|(k, _)| *k != key) {
            let found = rules_edit::find_script(prefix, &app.rules);
            self.script = Some((key, found));
        }
        self.script.as_ref().and_then(|(_, ir)| ir.as_ref())
    }
}

/// One variant as a painted row: its glyph, its name and its game type
/// at the right. Whether it was clicked.
fn variant_row(ui: &Ui, glyph: &'static str, v: &GameVariant, id: &str, on: bool) -> bool {
    let width = ui.content_region_avail()[0];
    let height = theme::control_h();
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###{id}"), [width, height]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + width, y + height], theme::Face::Bare, theme::Press { selected: on, hovered, held });
    controls::paint_mark(ui, &dl, Mark::Font(glyph), [x + 16.0, y + height * 0.5], theme::DIM);
    let kind = v.game_type().label();
    let kw = theme::caption_width(ui, &kind);
    theme::caption_text(
        ui,
        &dl,
        [x + width - 8.0 - kw, y + ((height - theme::CAPTION_SIZE) * 0.5).round()],
        theme::DIM,
        &kind,
    );
    let name = theme::fit(ui, &strip_icon(&v.name()), (width - 32.0 - 16.0 - kw).max(16.0));
    dl.add_text([x + 32.0, y + ((height - ui.text_line_height()) * 0.5).round()], theme::TEXT, &name);
    drop(dl);
    theme::nav_ring(ui);
    clicked
}

/// Where each line of tabs `widths` wide breaks within `avail`, a line
/// of one taking a tab from the line before it (a lone tab has no bar).
fn wrap_lines(widths: &[f32], avail: f32, gap: f32) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (i, w) in widths.iter().enumerate() {
        let next = if i == start { *w } else { used + gap + *w };
        if i > start && next > avail {
            lines.push(start..i);
            start = i;
            used = *w;
        } else {
            used = next;
        }
    }
    if start < widths.len() {
        lines.push(start..widths.len());
    }
    if let [.., prev, last] = lines.as_mut_slice()
        && last.len() == 1
        && prev.len() > 2
    {
        prev.end -= 1;
        last.start -= 1;
    }
    lines
}

/// The settings pages as rows of tabs; the page picked.
fn page_tabs(ui: &Ui, titles: &[String], selected: usize) -> Option<usize> {
    let widths: Vec<f32> = titles.iter().map(|t| theme::tab_width(ui, t, None)).collect();
    let mut picked = None;
    for (n, line) in wrap_lines(&widths, ui.content_region_avail()[0], theme::SEGMENT_GAP).into_iter().enumerate() {
        let shown: Vec<&str> = titles[line.clone()].iter().map(String::as_str).collect();
        let at = if line.contains(&selected) { selected - line.start } else { usize::MAX };
        if let Some(i) = controls::segmented(ui, &shown, &format!("variant-page-{n}"), at) {
            picked = Some(line.start + i);
        }
    }
    picked
}

/// Whether a choice reads as segments: a few short names. A longer one is
/// a list.
fn use_segments(labels: &[String]) -> bool {
    (2..=8).contains(&labels.len()) && labels.iter().map(|l| l.chars().count()).sum::<usize>() <= 36
}

/// The span a whole-number setting's bar runs over: its kind's own for a
/// byte, else from nothing to a generous top (four times the default, at
/// least 1000) that moves only when the value is already past it.
fn bar_span(kind: Kind, value: i32, default: i32) -> (i32, i32) {
    let (kind_lo, kind_hi) = match kind {
        Kind::U8 => return (0, 255),
        Kind::I16 => (i32::from(i16::MIN), i32::from(i16::MAX)),
        _ => (i32::MIN, i32::MAX),
    };
    let hi = default.saturating_abs().saturating_mul(4).max(1000).max(value);
    let lo = value.min(default).min(0);
    (lo.max(kind_lo), hi.min(kind_hi))
}

/// A choice of short names as segments, else a list: the index picked.
fn choice(ui: &Ui, id: &str, labels: &[String], at: Option<usize>, width: f32) -> Option<usize> {
    if use_segments(labels) {
        let shown: Vec<&str> = labels.iter().map(String::as_str).collect();
        return controls::segmented(ui, &shown, id, at.unwrap_or(usize::MAX));
    }
    let preview = at.map_or("not offered", |i| labels[i].as_str());
    let mut out = None;
    if let Some(_c) = theme::combo(ui, &format!("##{id}"), preview, width) {
        for (i, label) in labels.iter().enumerate() {
            if ui.selectable_config(label).selected(at == Some(i)).build() && at != Some(i) {
                out = Some(i);
            }
        }
    }
    out
}

/// The list: New, then the saves, then the built-ins.
pub fn list(ui: &Ui, app: &App, st: &mut VariantsUi, fonts: &Fonts, actions: &mut Vec<Action>) {
    if !states::panel(ui, app, Panel::VariantList) {
        return;
    }
    let Some(e) = app.variants.as_ref() else {
        return;
    };
    if let Some(_c) = theme::combo(ui, "##new-type", &st.new_type.label(), 140.0) {
        for t in GameType::ALL {
            if ui
                .selectable_config(t.label())
                .selected(t == st.new_type)
                .build()
            {
                st.new_type = t;
            }
        }
    }
    ui.same_line();
    let new = ToolItem::new(Mark::Font(icon::PLUS), "variant-new", "A new variant of this game type with its defaults");
    if controls::icon_tool(ui, &new) {
        actions.push(Action::NewVariant(st.new_type));
    }
    if let Some(_c) = theme::combo(ui, "##new-script", &format!("{} New from script...", icon::PLUS), ui.content_region_avail()[0]) {
        for (label, source) in rules_edit::starters() {
            if ui.selectable(&label) {
                actions.push(Action::NewVariantFromScript(source.to_string()));
            }
        }
        if app.rules.analysis.check.as_ref().is_some_and(|c| c.ok) {
            ui.separator();
            if ui.selectable(format!("The open script ({})", app.rules.title)) {
                actions.push(Action::NewVariantFromScript(app.rules.text.clone()));
            }
        }
    }
    ui.set_item_tooltip(
        "A new variant of a game type script, with its settings and option defaults",
    );
    ui.separator();
    let open = e.origin().cloned();
    theme::panel_body(ui, "##variant-list", || {
        theme::bold_text(ui, fonts, "Saved");
        if e.saved().is_empty() {
            states::empty(ui, "No saved variants: Save lists one here");
        }
        for (i, s) in e.saved().iter().enumerate() {
            let origin = Origin::Saved(s.dir.clone());
            let on = open.as_ref() == Some(&origin);
            if variant_row(ui, icon::FILE, &s.contents.variant, &format!("saved-{i}"), on) && !on {
                actions.push(Action::OpenVariant(origin));
            }
            ui.set_item_tooltip(&s.save_name);
        }
        ui.spacing();
        theme::bold_text(ui, fonts, "Built-in");
        if e.builtins().is_empty() {
            states::empty(ui, "No built-in variants: they are read from a disc");
        }
        for (i, v) in e.builtins().iter().enumerate() {
            let origin = Origin::Builtin(i);
            let on = open.as_ref() == Some(&origin);
            if variant_row(ui, icon::DISC, v, &format!("builtin-{i}"), on) && !on {
                actions.push(Action::OpenVariant(origin));
            }
            ui.set_item_tooltip("Built-in: read-only; copy it to edit");
        }
    });
}

/// The open variant: its name, then each settings page.
pub fn settings(ui: &Ui, app: &App, st: &mut VariantsUi, fonts: &Fonts, actions: &mut Vec<Action>) {
    if !states::panel(ui, app, Panel::VariantSettings) {
        return;
    }
    let Some(e) = app.variants.as_ref() else {
        return;
    };
    let Some(v) = e.current() else {
        return;
    };
    let read_only = e.is_read_only();
    let ty = v.game_type();

    let f = ui.push_font(fonts.bold);
    ui.text(format!("{}  {}", icon::SLIDERS, strip_icon(&v.name())));
    f.pop();
    ui.same_line();
    ui.text_disabled(format!(
        "{}{}",
        ty.label(),
        if e.is_dirty() { "   unsaved" } else { "" }
    ));

    if read_only {
        if st.copy_for.as_ref() != e.origin() {
            st.copy_name = e.suggested_copy_name().to_owned();
            st.copy_for = e.origin().cloned();
        }
        ui.text_colored(
            theme::WARN,
            format!("{} Built-in variant: copy it to edit.", icon::INFO),
        );
        ui.set_next_item_width(260.0);
        ui.input_text("##copy-name", &mut st.copy_name)
            .hint("Name of the copy")
            .build();
        clip_name(&mut st.copy_name);
        ui.same_line();
        let copy = ToolItem::new(Mark::Font(icon::COPY), "variant-copy", "Copy it under the name typed, to edit the copy");
        if controls::icon_tool(ui, &copy) {
            actions.push(Action::CopyBuiltin(st.copy_name.clone()));
        }
    } else {
        let mut name = v.name();
        ui.align_text_to_frame_padding();
        ui.text_disabled("Name");
        ui.same_line_with_pos(110.0);
        ui.set_next_item_width(-1.0);
        if ui.input_text("##variant-name", &mut name).build() {
            clip_name(&mut name);
            actions.push(Action::SetVariantName(name));
        }
    }
    ui.separator();

    let defaults = e.schema().new_variant(ty);
    // The pages as tabs, outside the read-only grey so a built-in can be
    // read page by page.
    let pages = e.schema().pages_for(ty);
    if let Some(only) = st.only_page.take()
        && let Some(i) = pages.iter().position(|p| p.title.contains(only.as_str()))
    {
        st.page = i;
    }
    st.page = st.page.min(pages.len().saturating_sub(1));
    let titles: Vec<String> = pages.iter().map(|p| p.title.clone()).collect();
    if let Some(i) = page_tabs(ui, &titles, st.page) {
        st.page = i;
    }
    // The script the record names, when this editor has it.
    let prefix = e.script_prefix();
    let script = prefix.and_then(|p| st.script_for(app, p).map(|ir| script_view(ir, v)));
    let marked: &[SettingId] = script
        .as_ref()
        .map_or(&[], |s| s.marked_settings.as_slice());
    let disabled = ui.begin_disabled_with_cond(read_only);
    {
        if let Some(prefix) = prefix {
            script_section(ui, prefix, script.as_ref(), actions);
        }
        if let Some(page) = pages.get(st.page) {
            let flags = TableFlags::ROW_BG | TableFlags::BORDERS_INNER_V;
            if let Some(_t) = ui.begin_table_with_flags(format!("##page-table-{}", page.id), 2, flags) {
                ui.table_setup_column(
                    "Setting",
                    TableColumnFlags::NONE,
                    Some(TableColumnWidth::Fixed(230.0)),
                );
                ui.table_setup_column(
                    "Value",
                    TableColumnFlags::NONE,
                    Some(TableColumnWidth::Stretch(1.0)),
                );
                for id in &page.settings {
                    ui.table_next_row();
                    ui.table_next_column();
                    let quick = marked.contains(id);
                    if let Some(x) = setting_row(ui, e, *id, v, &defaults, fonts, quick) {
                        actions.push(Action::SetSetting(*id, x));
                    }
                }
            }
        }
        if let Some(a) = more_options(ui, v) {
            actions.push(a);
        }
    }
    disabled.end();
}

/// The Script section: the script the record names (its name and
/// description, how it scores, the Quick Options rows it marks) and a row
/// per option, which edits the block's option bits as one undo step
/// ([`Action::SetScriptOption`]). `view` is `None` when this editor does
/// not have the script.
fn script_section(ui: &Ui, prefix: [u8; 8], view: Option<&ScriptView>, actions: &mut Vec<Action>) {
    let title = view.map_or_else(
        || format!("Script {}", rules_edit::hex_prefix(prefix)),
        |s| format!("Script: {}", s.name),
    );
    if !theme::fold(ui, format!("{title}##variant-script"), true) {
        return;
    }
    let Some(view) = view else {
        ui.text_colored(
            theme::WARN,
            format!(
                "{} This variant names a script this editor does not have. Open it in the \
                 script editor to see its options; its settings stay as they are.",
                icon::INFO
            ),
        );
        return;
    };
    if !view.about.is_empty() {
        ui.text_wrapped(&view.about);
    }
    if view.carrier_scoring {
        ui.text_disabled("Scored by the built-in game it uses.");
    }
    if !view.marks.is_empty() {
        ui.text_disabled(format!("{} Quick Options", icon::FLAG));
        for m in &view.marks {
            ui.bullet_text(format!(
                "{}: {}{}",
                m.label,
                m.text,
                if m.option { "  (option)" } else { "" }
            ));
        }
    }
    if view.options.is_empty() {
        return;
    }
    let flags = TableFlags::ROW_BG | TableFlags::BORDERS_INNER_V;
    let Some(_t) = ui.begin_table_with_flags("##variant-script-options", 2, flags) else {
        return;
    };
    ui.table_setup_column(
        "Option",
        TableColumnFlags::NONE,
        Some(TableColumnWidth::Fixed(230.0)),
    );
    ui.table_setup_column(
        "Value",
        TableColumnFlags::NONE,
        Some(TableColumnWidth::Stretch(1.0)),
    );
    for o in &view.options {
        ui.table_next_row();
        ui.table_next_column();
        ui.align_text_to_frame_padding();
        ui.text(&o.label);
        let help = if o.description.is_empty() {
            "No help text."
        } else {
            o.description.as_str()
        };
        ui.set_item_tooltip(format!("{help} (default: {})", o.text(o.default)));
        if o.quick {
            ui.same_line();
            ui.text_disabled(icon::FLAG);
            ui.set_item_tooltip("Marked by the script: shown in the lobby's Quick Options");
        }
        ui.table_next_column();
        if let Some(value) = option_row(ui, o) {
            actions.push(Action::SetScriptOption(o.index, value));
        }
    }
}

/// One option's widget; the new value when the user changed it.
fn option_row(ui: &Ui, o: &OptionView) -> Option<i32> {
    let sid = format!("script-option-{}", o.index);
    match &o.kind {
        OptionKind::Bool => {
            let on = o.value != 0;
            controls::switch(ui, "", &sid, on).then_some(i32::from(!on))
        }
        OptionKind::Int { lo, hi } => {
            let mut x = o.value as f32;
            let bar = ValueBar { label: "", lo: *lo as f32, hi: *hi as f32, decimals: 0, unit: "" };
            let width = ui.content_region_avail()[0].clamp(120.0, 220.0);
            controls::value_bar(ui, &format!("##{sid}"), &mut x, width, bar)
                .then(|| (x.round() as i32).clamp(*lo, *hi))
                .filter(|n| *n != o.value)
        }
        OptionKind::Enum { lo, values } => {
            let at = usize::try_from(o.value - lo).ok().filter(|i| *i < values.len());
            let width = ui.content_region_avail()[0];
            choice(ui, &sid, values, at, width).map(|i| lo + i as i32).filter(|v| *v != o.value)
        }
    }
}

/// The `hx` extras the settings table has rows for (gravity, damage,
/// shield, health, unlimited grenades; docs/extensions/game/game-options.md section
/// 3) and the team count (setting 93, also a table row). Each is edited
/// as its settings row ([`Action::SetVariantRow`]), the way a script's
/// `settings` block names it; the extras no row stores are not shown.
/// Returns the action for what the user changed.
fn more_options(ui: &Ui, v: &GameVariant) -> Option<Action> {
    if !theme::fold(ui, "More options (h2recomp)##variant-ext", false) {
        return None;
    }
    if let ext::Block::Ignored(why) = v.ext_state() {
        ui.text_colored(
            theme::WARN,
            format!(
                "{} The stored options are ignored ({why}); editing replaces them.",
                icon::INFO
            ),
        );
    }
    let now = v.ext();
    let mut out = None;
    let flags = TableFlags::ROW_BG | TableFlags::BORDERS_INNER_V;
    let _t = ui.begin_table_with_flags("##variant-ext-table", 2, flags)?;
    ui.table_setup_column(
        "Setting",
        TableColumnFlags::NONE,
        Some(TableColumnWidth::Fixed(230.0)),
    );
    ui.table_setup_column(
        "Value",
        TableColumnFlags::NONE,
        Some(TableColumnWidth::Stretch(1.0)),
    );
    let (lo, hi) = (*ext::GRAVITY.start(), *ext::GRAVITY.end());
    let (plo, phi) = (*ext::PERCENT.start(), *ext::PERCENT.end());
    for (row, label, id, tip, value, range) in [
        (
            "gravity",
            "Gravity (%)",
            "##ext-gravity",
            "Gravity for everyone, as a percent of the game's. The Low Gravity \
             skull halves it again. Applied by the host and on Live (not on \
             System Link, where every machine plays the game's own).",
            i32::from(now.gravity),
            (lo, hi),
        ),
        (
            "damage",
            "Damage (%)",
            "##ext-damage",
            "Damage every player deals, as a percent of the game's. Players \
             only (vehicles keep theirs). Applied by the host and its guests \
             on Live (not on System Link).",
            i32::from(now.damage),
            (plo, phi),
        ),
        (
            "shield",
            "Shields (%)",
            "##ext-shield",
            "How much every player's shield holds, as a percent of the game's. \
             Players only (vehicles keep theirs). Applied by the host and its \
             guests on Live (not on System Link).",
            i32::from(now.shield),
            (plo, phi),
        ),
        (
            "health",
            "Health (%)",
            "##ext-health",
            "How much every player's body holds, as a percent of the game's. \
             Players only (vehicles keep theirs). Applied by the host and its \
             guests on Live (not on System Link).",
            i32::from(now.health),
            (plo, phi),
        ),
        (
            "speed",
            "Movement speed (%)",
            "##ext-speed",
            "How fast every player moves, as a percent of the game's. A \
             carrier's or the Juggernaut's own speed is scaled too. Applied \
             by the host and its guests on Live (not on System Link).",
            i32::from(now.speed),
            (plo, phi),
        ),
    ] {
        ui.table_next_row();
        ui.table_next_column();
        ui.align_text_to_frame_padding();
        ui.text(label);
        ui.set_item_tooltip(tip);
        ui.table_next_column();
        let mut x = value as f32;
        let bar = ValueBar { label: "", lo: f32::from(range.0), hi: f32::from(range.1), decimals: 0, unit: "%" };
        if controls::value_bar(ui, id, &mut x, 200.0, bar) {
            let x = (x.round() as i32).clamp(range.0.into(), range.1.into());
            if x != value {
                out = Some(Action::SetVariantRow(row.into(), x));
            }
        }
    }
    ui.table_next_row();
    ui.table_next_column();
    ui.align_text_to_frame_padding();
    ui.text("Unlimited grenades");
    ui.set_item_tooltip(
        "Grenades never run out: everyone keeps at least four of each",
    );
    ui.table_next_column();
    let on = now.unlimited_grenades;
    if controls::switch(ui, "", "ext-grenades", on) {
        out = Some(Action::SetVariantRow(
            "unlimited_grenades".into(),
            i32::from(!on),
        ));
    }
    let teams = team_count_row(ui, v);
    let weapons = weapon_rows(ui, v);
    out.or_else(|| teams.map(|t| Action::SetVariantRow("team_count".into(), t)))
        .or(weapons)
}

/// The weapons of ours the starting and secondary weapon can be, beyond
/// the record's list (docs/extensions/game/game-options.md, "Any weapon as the
/// starting or secondary weapon"): a choice of each slot, "Not Used" for
/// the record's own. The action for what the user changed.
fn weapon_rows(ui: &Ui, v: &GameVariant) -> Option<Action> {
    let now = v.ext();
    let mut out = None;
    for (secondary, label, tip, id, widget) in [
        (
            false,
            "Other starting weapon",
            "A weapon the map's list lacks, given as the starting weapon in \
             place of the one set above. The map must carry it, or the one \
             above is used. Applied by the host (not on System Link).",
            now.primary,
            "##ext-primary",
        ),
        (
            true,
            "Other secondary weapon",
            "A weapon the map's list lacks, given as the secondary weapon in \
             place of the one set above. The map must carry it, or the one \
             above is used. Applied by the host (not on System Link).",
            now.secondary,
            "##ext-secondary",
        ),
    ] {
        ui.table_next_row();
        ui.table_next_column();
        ui.align_text_to_frame_padding();
        ui.text(label);
        ui.set_item_tooltip(tip);
        ui.table_next_column();
        if let Some(_c) = theme::combo(ui, &widget, &ext_weapons::name(id), ui.content_region_avail()[0]) {
            let steps = std::iter::once(0u16).chain(ext_weapons::TABLE.iter().map(|w| w.id));
            for step in steps {
                if ui
                    .selectable_config(ext_weapons::name(step))
                    .selected(step == id)
                    .build()
                    && step != id
                {
                    out = Some(Action::SetVariantWeapon(secondary, step));
                }
            }
        }
    }
    out
}

/// Team count (setting 93, `+0xb4`): how many teams the game makes,
/// capped by the map's; 0 is the map's own (docs/extensions/game/game-options.md,
/// "Team count"). The new value when changed.
fn team_count_row(ui: &Ui, v: &GameVariant) -> Option<i32> {
    ui.table_next_row();
    ui.table_next_column();
    ui.align_text_to_frame_padding();
    ui.text("Team count");
    ui.set_item_tooltip(
        "How many teams a team game makes, at most the map's",
    );
    ui.table_next_column();
    let now = v.get(record::TEAM_COUNT).unwrap_or(0);
    let labels: Vec<String> = record::TEAM_COUNTS
        .iter()
        .map(|t| if *t == 0 { "Map default".to_owned() } else { t.to_string() })
        .collect();
    let at = record::TEAM_COUNTS.iter().position(|t| *t == now);
    let width = ui.content_region_avail()[0];
    choice(ui, "team-count", &labels, at, width)
        .map(|i| record::TEAM_COUNTS[i])
        .filter(|t| *t != now)
}

/// Keeps a typed name within the record's limit.
fn clip_name(name: &mut String) {
    if name.encode_utf16().count() > record::MAX_NAME_UNITS {
        let mut out = String::new();
        for c in name.chars() {
            if out.encode_utf16().count() + c.len_utf16() > record::MAX_NAME_UNITS {
                break;
            }
            out.push(c);
        }
        *name = out;
    }
}

/// One setting: its title (bold when changed from the default, help on
/// hover) and its widget. Returns a new value when the user changed it.
fn setting_row(
    ui: &Ui,
    e: &VariantEditor,
    id: SettingId,
    v: &GameVariant,
    defaults: &GameVariant,
    fonts: &Fonts,
    quick: bool,
) -> Option<i32> {
    let value = v.get(id)?;
    let schema = e.schema();
    let def = schema.settings.get(&id);
    let changed = defaults.get(id) != Some(value);
    ui.align_text_to_frame_padding();
    if changed {
        let f = ui.push_font(fonts.bold);
        ui.text(schema.title(id));
        f.pop();
    } else {
        ui.text(schema.title(id));
    }
    let help = def
        .map(|d| d.help.as_str())
        .filter(|h| !h.is_empty())
        .unwrap_or("No help text.");
    let default_text = defaults
        .get(id)
        .map(|d| e.value_text(id, d))
        .unwrap_or_default();
    ui.set_item_tooltip(format!("{help} (default: {default_text})"));
    if quick {
        ui.same_line();
        ui.text_disabled(icon::FLAG);
        ui.set_item_tooltip("Marked by the script: shown in the lobby's Quick Options");
    }
    ui.table_next_column();
    let sid = format!("setting-{}", id.0);
    match def.filter(|d| !d.choices.is_empty()) {
        Some(d) => {
            // Ours: the game plays it; its own editor shows it too under
            // h2recomp (docs/extensions/game/game-options.md).
            let labels: Vec<String> = d
                .choices
                .iter()
                .map(|c| if c.ours { format!("{}  (h2recomp)", c.label) } else { c.label.clone() })
                .collect();
            let at = d.choices.iter().position(|c| c.value == value);
            let width = ui.content_region_avail()[0];
            let picked = choice(ui, &sid, &labels, at, width);
            if at.is_none() {
                ui.same_line();
                ui.text_colored(theme::WARN, format!("{value} (not offered)"));
            }
            picked.map(|i| d.choices[i].value).filter(|v| *v != value)
        }
        None => {
            let kind = record::field(id)?.kind;
            if matches!(kind, Kind::Bit16(_) | Kind::Bit32(_) | Kind::Bool8) {
                let on = value != 0;
                controls::switch(ui, "", &sid, on).then_some(i32::from(!on))
            } else {
                let (lo, hi) = bar_span(kind, value, defaults.get(id).unwrap_or(0));
                let mut x = value as f32;
                let bar = ValueBar { label: "", lo: lo as f32, hi: hi as f32, decimals: 0, unit: "" };
                let width = ui.content_region_avail()[0].clamp(120.0, 220.0);
                controls::value_bar(ui, &format!("##{sid}"), &mut x, width, bar)
                    .then(|| (x.round() as i32).clamp(lo, hi))
                    .filter(|n| *n != value)
            }
        }
    }
}

/// The open variant's actions, what the game would reject, and the
/// changes from the type's defaults; importing.
pub fn inspector(
    ui: &Ui,
    app: &App,
    st: &mut VariantsUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    if !states::panel(ui, app, Panel::VariantInspector) {
        return;
    }
    let Some(e) = app.variants.as_ref() else {
        return;
    };
    let current = e.current();
    let saved = matches!(e.origin(), Some(Origin::Saved(_)));
    let revert = ToolItem::new(Mark::Font(icon::UNDO), "variant-revert", "Back to the last save")
        .off((!e.has_changes()).then_some("Nothing changed since the last save"));
    let delete = ToolItem::new(Mark::Font(icon::TRASH), "variant-delete", "Delete this saved variant")
        .off((!saved).then_some("Only a saved variant can be deleted"));
    let export = ToolItem::new(Mark::Font(icon::PACKAGE), "variant-export", "Write it as a portable .h2variant file to share")
        .off(current.is_none().then_some("No variant is open"));
    let import = ToolItem::new(Mark::Font(icon::PACKAGE_OPEN), "variant-import", "Open a .h2variant file as a new, unsaved variant");
    match controls::icon_toolbar(ui, &[[revert, delete].as_slice(), [export, import].as_slice()]) {
        Some((0, 0)) => actions.push(Action::RevertVariant),
        Some((0, _)) => actions.push(Action::DeleteVariant),
        Some((1, 0)) => {
            if let Some(p) = export_dialog(dialogs, current) {
                actions.push(export_action(p, &st.suggest, st.suggestable.as_deref().unwrap_or_default()));
            }
        }
        Some((1, _)) => {
            if let Some(p) = import_dialog(dialogs) {
                actions.push(Action::ImportVariantFile(p));
            }
        }
        _ => {}
    }
    suggest_section(ui, app, st);
    ui.separator();

    if let Some(v) = current {
        let issues = e.issues();
        if issues.is_empty() {
            ui.text_colored(
                theme::DIM,
                format!("{} The game accepts this variant.", icon::CHECK),
            );
        } else {
            ui.text_colored(
                theme::ERROR,
                format!(
                    "{} The game would not accept this ({})",
                    icon::ALERT,
                    issues.len()
                ),
            );
            for i in &issues {
                ui.bullet_text(i.to_string());
            }
        }
        ui.spacing();
        let diff = e.schema().diff_from_defaults(v);
        theme::bold_text(
            ui,
            fonts,
            &format!(
                "Changes from the {} defaults ({})",
                v.game_type().label(),
                diff.len()
            ),
        );
        if diff.is_empty() {
            ui.text_disabled("None: the type's defaults.");
        }
        for (id, was, now) in &diff {
            ui.text_wrapped(format!(
                "{}: {} -> {}",
                e.schema().title(*id),
                e.value_text(*id, *was),
                e.value_text(*id, *now)
            ));
        }
        ui.separator();
    }

    if theme::fold(ui, "Paste a portable variant", false) {
        ui.input_text_multiline("##import-text", &mut st.import_text, [-1.0, 90.0])
            .build();
        let paste = ToolItem::new(Mark::Font(icon::PACKAGE_OPEN), "variant-import-text", "Import the pasted text as a new variant")
            .off(st.import_text.trim().is_empty().then_some("Paste a portable variant above first"));
        if controls::icon_tool(ui, &paste) {
            actions.push(Action::ImportVariantText(std::mem::take(
                &mut st.import_text,
            )));
        }
    }
}

fn export_dialog(dialogs: bool, v: Option<&GameVariant>) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = v
        .map(|v| strip_icon(&v.name()))
        .unwrap_or_else(|| "variant".into());
    rfd::FileDialog::new()
        .set_title("Export a game variant")
        .add_filter("Game variant", &[variants::portable::EXTENSION])
        .set_file_name(format!("{name}.{}", variants::portable::EXTENSION))
        .save_file()
}

pub fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Open a game variant")
        .add_filter("Game variant", &[variants::portable::EXTENSION])
        .pick_file()
}

/// What Export writes: the plain file with nothing ticked, else a version-2
/// file whose `maps` are the ticked map variants, in the order ticked.
fn export_action(
    path: PathBuf,
    ticked: &[String],
    known: &[forge::files::variants::Suggestable],
) -> Action {
    let maps: Vec<_> = ticked
        .iter()
        .filter_map(|id| known.iter().find(|s| s.id.to_string() == *id))
        .map(|s| variants::portable::MapSuggestion {
            base: s.base.to_string(),
            variant: s.id.to_string(),
            name: s.name.clone(),
        })
        .collect();
    if maps.is_empty() {
        Action::ExportVariant(path)
    } else {
        Action::ExportVariantWith(path, maps)
    }
}

/// The "Suggest map variants" section: this machine's map variants, ticked
/// for the next Export. A game variant only suggests: the lobby opens its
/// Map Variant picker on one (docs/extensions/forge/forge-map-variants.md).
fn suggest_section(ui: &Ui, app: &App, st: &mut VariantsUi) {
    let origin = app.variants.as_ref().and_then(|e| e.origin().cloned());
    if st.suggest_for != origin {
        st.suggest.clear();
        st.suggest_for = origin;
    }
    if !theme::fold(ui, "Suggest map variants", false) {
        return;
    };
    let refresh = ToolItem::new(Mark::Font(icon::ROTATE), "variant-suggest-refresh", "Read the map variants on this machine again");
    if st.suggestable.is_none() || controls::icon_tool(ui, &refresh) {
        let data = app.data_root();
        let set = crate::app::assets::read_set(&data);
        st.suggestable = Some(
            forge::files::variants::suggestable_with(
                &data,
                &crate::app::forge_variants::store_packaged(&set),
            )
            .unwrap_or_default(),
        );
    }
    ui.text_wrapped(
        "Tick the map variants this game variant was made for. The lobby's Map Variant picker opens on one; nothing is changed for the player.",
    );
    let known = st.suggestable.clone().unwrap_or_default();
    if known.is_empty() {
        ui.text_disabled("No saved map variants on this machine.");
    }
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    for (k, s) in known.iter().enumerate() {
        let id = s.id.to_string();
        let on = st.suggest.contains(&id);
        let full = st.suggest.len() >= variants::portable::MAX_MAPS && !on;
        let text = format!("{} ({})", s.name, s.map);
        let width = controls::filter_chip_width(ui, None, &text);
        if k > 0 && ui.item_rect_max()[0] + 6.0 + width <= right {
            ui.same_line_with_spacing(0.0, 6.0);
        }
        let d = ui.begin_disabled_with_cond(full);
        if controls::filter_chip(ui, None, &text, &format!("map-{id}"), on) {
            if on {
                st.suggest.retain(|x| *x != id);
            } else {
                st.suggest.push(id.clone());
            }
        }
        d.end();
    }
    if st.suggest.len() >= variants::portable::MAX_MAPS {
        ui.text_disabled(format!("At most {} are suggested.", variants::portable::MAX_MAPS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge::files::variants::{Source, Suggestable};
    use forge_doc::Sha256;

    fn known(name: &str) -> Suggestable {
        Suggestable {
            source: Source::Saved,
            map: "fixture".into(),
            file: name.into(),
            name: name.into(),
            base: Sha256::of(b"base"),
            id: Sha256::of(name.as_bytes()),
        }
    }

    #[test]
    fn export_writes_the_ticked_map_variants_in_the_order_ticked() {
        let all = [known("Castle"), known("Tower")];
        let path = PathBuf::from("v.h2variant");
        // Nothing ticked: the plain export.
        assert!(matches!(export_action(path.clone(), &[], &all), Action::ExportVariant(_)));
        let ticked = [all[1].id.to_string(), all[0].id.to_string()];
        let Action::ExportVariantWith(p, maps) = export_action(path.clone(), &ticked, &all) else {
            panic!("a tick makes a version-2 export");
        };
        assert_eq!(p, path);
        let names: Vec<_> = maps.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Tower", "Castle"]);
        assert_eq!(maps[0].base, all[1].base.to_string());
        // A tick whose map variant has gone from the list is dropped.
        let gone = [Sha256::of(b"gone").to_string()];
        assert!(matches!(export_action(path, &gone, &all), Action::ExportVariant(_)));
    }

    #[test]
    fn tabs_wrap_and_never_leave_one_alone() {
        // Four tabs of 40 fit two to a line in 100.
        assert_eq!(wrap_lines(&[40.0; 4], 100.0, 2.0), vec![0..2, 2..4]);
        // Five would leave a lone tab: the line before gives one up.
        assert_eq!(wrap_lines(&[40.0; 5], 170.0, 2.0), vec![0..3, 3..5]);
        assert_eq!(wrap_lines(&[40.0; 3], 500.0, 2.0), vec![0..3]);
        assert!(wrap_lines(&[], 100.0, 2.0).is_empty());
    }

    #[test]
    fn a_short_choice_is_segments_and_a_long_one_a_list() {
        let few: Vec<String> = ["Off", "On", "Auto"].iter().map(|s| s.to_string()).collect();
        assert!(use_segments(&few));
        assert!(!use_segments(&few[..1]));
        let many: Vec<String> = (0..12).map(|i| i.to_string()).collect();
        assert!(!use_segments(&many));
        let long: Vec<String> = vec!["A rather long name".into(), "Another long name here".into()];
        assert!(!use_segments(&long));
    }

    #[test]
    fn a_bar_spans_the_kind_and_grows_only_past_a_value_beyond_it() {
        assert_eq!(bar_span(Kind::U8, 7, 3), (0, 255));
        assert_eq!(bar_span(Kind::I32, 50, 10), (0, 1000));
        assert_eq!(bar_span(Kind::I32, 5000, 10), (0, 5000));
        assert_eq!(bar_span(Kind::I32, -20, 0), (-20, 1000));
        assert_eq!(bar_span(Kind::I16, 40, 1_000_000), (0, i32::from(i16::MAX)));
    }
}
