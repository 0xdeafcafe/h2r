//! The Library (docs/apps/studio/frame.md, "Library"): every tag of the
//! repository as one row by path, with no roots, not one per map. Each row
//! is a chip's columns: type, name, the bench it opens in, the maps that
//! hold it (a count, and its variants when the maps differ), its origin and
//! who changes it. The selected row lists its variants beneath it, each with
//! the maps that share it. Enter or a double-click opens a row from Here
//! (the all-maps scope); Space peeks it. The rows are `library.list`'s, read
//! again when the query changes.
use dear_imgui_rs::{Key, MouseButton, TableColumnFlags, TableColumnWidth, TableFlags, Ui};
use serde_json::{Value, json};

use crate::app::frame::NodeType;
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;

const TYPES: [(&str, &str); 9] = [
    ("", "any"),
    ("T", "[T] Tag data"),
    ("M", "[M] Model"),
    ("H", "[H] Material"),
    ("B", "[B] Bitmap"),
    ("S", "[S] Sound"),
    ("A", "[A] Animation"),
    ("F", "[F] Effect"),
    ("U", "[U] Screen, HUD"),
];
const ORIGINS: [(&str, &str); 3] = [("", "any"), ("disc", "disc"), ("map pack", "map pack")];

#[derive(Default)]
pub struct LibraryUi {
    text: String,
    ty: usize,
    origin: usize,
    /// The query the rows were read for, and the answer.
    read: Option<(Value, Result<Value, String>)>,
    selected: Option<String>,
}

impl LibraryUi {
    /// The addresses of the rows last read.
    pub fn shown(&self) -> Vec<String> {
        match &self.read {
            Some((_, Ok(v))) => v["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["address"].as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn query(&self, here: Option<&str>) -> Value {
        let mut q = json!({"limit": 400, "here": here});
        if !self.text.trim().is_empty() {
            q["text"] = json!(self.text.trim());
        }
        if self.ty > 0 {
            q["type"] = json!(TYPES[self.ty].0);
        }
        if self.origin > 0 {
            q["origin"] = json!(ORIGINS[self.origin].0);
        }
        q
    }
}

/// Draw the Library in the current window; `id` keeps the drawer's and
/// Here's apart.
pub fn draw(ui: &Ui, app: &mut App, st: &mut LibraryUi, id: &str, _actions: &mut Vec<Action>) {
    let here = crate::app::places::here_map(app);
    let query = st.query(here.as_deref());
    let stale = st.read.as_ref().is_none_or(|(q, r)| *q != query || r.is_err());
    if stale {
        let mut params = query.clone();
        if let Some(o) = params.as_object_mut() {
            o.remove("here");
        }
        let answer = crate::api::bench::library_json(app, &params);
        st.read = Some((query, answer));
    }
    let answer = st.read.as_ref().map(|(_, a)| a.clone());
    let (total, all, maps) = match &answer {
        Some(Ok(v)) => (v["total"].as_u64().unwrap_or(0), v["all"].as_u64().unwrap_or(0), v["maps"].as_u64().unwrap_or(0)),
        _ => (0, 0, 0),
    };
    ui.text(format!("Library: every tag of every map ({maps} maps, {all} tags)"));
    ui.same_line();
    ui.text_disabled("Cmd+L");
    ui.set_next_item_width((ui.content_region_avail()[0] * 0.4).max(160.0));
    ui.input_text(format!("##library-text-{id}"), &mut st.text)
        .hint(format!("{} Search the path", theme::icon::SEARCH))
        .build();
    ui.same_line();
    ui.set_next_item_width(150.0);
    if let Some(_c) = ui.begin_combo(format!("Type##library-type-{id}"), TYPES[st.ty].1) {
        for (i, (_, label)) in TYPES.iter().enumerate() {
            if ui.selectable_config(*label).selected(st.ty == i).build() {
                st.ty = i;
            }
        }
    }
    ui.same_line();
    ui.set_next_item_width(110.0);
    if let Some(_c) = ui.begin_combo(format!("Origin##library-origin-{id}"), ORIGINS[st.origin].1) {
        for (i, (_, label)) in ORIGINS.iter().enumerate() {
            if ui.selectable_config(*label).selected(st.origin == i).build() {
                st.origin = i;
            }
        }
    }
    let rows = match answer {
        Some(Ok(v)) => v["rows"].as_array().cloned().unwrap_or_default(),
        Some(Err(e)) => {
            ui.text_disabled(format!("The Library reads the Index: {e}"));
            return;
        }
        None => Vec::new(),
    };
    let mut open = None;
    let footer = ui.frame_height_with_spacing();
    let flags = TableFlags::ROW_BG
        | TableFlags::BORDERS_INNER_V
        | TableFlags::SCROLL_Y
        | TableFlags::RESIZABLE;
    let avail = ui.content_region_avail();
    if let Some(_t) = ui.begin_table_with_sizing(
        format!("##library-table-{id}"),
        6,
        flags,
        [avail[0], (avail[1] - footer).max(40.0)],
        0.0,
    ) {
        ui.table_setup_scroll_freeze(0, 1);
        for (name, w) in [("TYPE", 0.5), ("NAME", 3.0), ("OPENS IN", 0.9), ("IN MAPS", 1.3), ("ORIGIN", 0.9), ("CHANGED BY", 1.2)] {
            ui.table_setup_column(name, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(w)));
        }
        ui.table_headers_row();
        for row in &rows {
            let Some(a) = row["address"].as_str().and_then(|s| Address::parse(s).ok()) else {
                continue;
            };
            let address = a.to_string();
            let t = NodeType::of(&a);
            ui.table_next_row();
            ui.table_next_column();
            // A chip says only what the row's place does not
            // (docs/apps/studio/frame.md, "Controls"): with a Type chosen,
            // every row is of it.
            let mark = t.mark.to_string();
            if mark != TYPES[st.ty].0 {
                ui.text_colored(t.colour(), format!("[{mark}]"));
                super::controls::record_chip(&mark, TYPES[st.ty].0);
            }
            ui.table_next_column();
            let label = format!(
                "{} {}##lib-{id}-{address}",
                row["group"].as_str().unwrap_or(""),
                row["name"].as_str().unwrap_or("")
            );
            let selected = st.selected.as_deref() == Some(address.as_str());
            if ui
                .selectable_config(&label)
                .selected(selected)
                .allow_double_click(true)
                .span_all_columns(true)
                .build()
            {
                st.selected = Some(address.clone());
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    open = Some(a.clone());
                }
            }
            if ui.is_item_hovered() {
                app.frame.hovered = Some(a.clone());
                if let Some(p) = row["path"].as_str() {
                    ui.set_item_tooltip(p);
                }
            }
            ui.table_next_column();
            ui.text(row["opens_in"].as_str().unwrap_or(t.destination));
            ui.table_next_column();
            let in_maps = row["in_maps"].as_str().unwrap_or("").to_owned();
            match row["here"].as_bool() {
                Some(false) => ui.text_disabled(format!("{in_maps}, not here")),
                _ => ui.text(in_maps),
            }
            ui.table_next_column();
            ui.text(row["origin"].as_str().unwrap_or(""));
            ui.table_next_column();
            let changed: Vec<&str> = row["changed_by"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if changed.is_empty() {
                ui.text_disabled("-");
            } else {
                ui.text(changed.join(", "));
            }
            // The copies of the selected row sit beneath it, each variant with
            // the maps that share it.
            if selected {
                for c in row["copies"].as_array().into_iter().flatten() {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.table_next_column();
                    let hash = c["hash"].as_str().map(|h| &h[..h.len().min(8)]).unwrap_or("");
                    let count = c["count"].as_u64().unwrap_or(0) as usize;
                    ui.text_disabled(format!(
                        "  variant {}  {hash}  {}",
                        c["label"].as_str().unwrap_or(""),
                        crate::app::frame::plural(count, "map", "maps"),
                    ));
                    ui.table_next_column();
                    ui.table_next_column();
                    let maps: Vec<&str> = c["maps"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    ui.text_disabled(maps.join(", "));
                }
            }
        }
    }
    if total as usize > rows.len() {
        ui.text_disabled(format!("{} of {total} shown: type to narrow   ", rows.len()));
        ui.same_line();
    }
    ui.text_disabled("Enter open   Space peek   P place   B bring: P and B come with take");
    if ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
        open = st.selected.as_deref().and_then(|s| Address::parse(s).ok());
    }
    if let Some(a) = open {
        // A row opens from Here: the chain starts again at it.
        app.frame.chain.restore(None);
        super::frame::hop(app, a);
    }
}
