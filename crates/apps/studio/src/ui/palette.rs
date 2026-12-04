//! Studio's keyboard command bar. Local clicks and keyboard picks run on
//! the same API instance as socket clients, including its registered providers.
use dear_imgui_rs::{Key, MouseButton, Ui, WindowFlags};
use serde_json::{Value, json};
use studio_proto::method as m;

use crate::api::Api;
use crate::app::App;
use crate::theme::{self, icon};

const POPUP: &str = "Command bar###palette";

#[derive(Clone, Copy, Default)]
pub(super) enum Mode {
    #[default]
    All,
    Open,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Open => "open",
        }
    }
}

#[derive(Default)]
pub(super) struct PaletteUi {
    opening: Option<Mode>,
    mode: Mode,
    query: String,
    entries: Vec<Value>,
    selected: usize,
    form: Option<Vec<String>>,
    error: Option<String>,
    focus: bool,
}

impl PaletteUi {
    pub fn open(&mut self, mode: Mode) {
        self.opening = Some(mode);
    }

    pub fn is_open(&self, ui: &Ui) -> bool {
        self.opening.is_some() || ui.is_popup_open(POPUP)
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, api: &mut Api) {
        let opening = self.opening.take();
        if let Some(mode) = opening {
            *self = Self {
                mode,
                focus: true,
                ..Self::default()
            };
            api.begin_command_bar();
            ui.open_popup(POPUP);
        }
        let Some(_popup) = ui
            .begin_modal_popup_config(POPUP)
            .flags(
                WindowFlags::ALWAYS_AUTO_RESIZE
                    | WindowFlags::NO_SAVED_SETTINGS
                    | WindowFlags::NO_MOVE,
            )
            .begin()
        else {
            api.end_command_bar();
            return;
        };
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            if self.form.take().is_some() {
                self.focus = true;
                self.error = None;
            } else {
                ui.close_current_popup();
                api.end_command_bar();
            }
            return;
        }

        let width = theme::PALETTE_WIDTH.min(ui.main_viewport().work_size()[0] * 0.9);
        let enter = ui.is_key_pressed_with_repeat(Key::Enter, false)
            || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
        if let Some(inputs) = self.form.as_mut() {
            let entry = &self.entries[self.selected];
            let fields = fields(entry);
            if draw_fields(
                ui,
                width,
                entry,
                fields,
                inputs,
                std::mem::take(&mut self.focus),
            ) || enter
            {
                match arguments(fields, inputs) {
                    Ok(params) => self.run(ui, app, api, params),
                    Err(error) => self.error = Some(error),
                }
            }
        } else {
            if std::mem::take(&mut self.focus) {
                ui.set_keyboard_focus_here();
            }
            ui.set_next_item_width(width);
            let query_id = match self.mode {
                Mode::All => "##palette-query",
                Mode::Open => "##open-query",
            };
            let changed = ui
                .input_text(query_id, &mut self.query)
                .hint(match self.mode {
                    Mode::Open => "Open a level, project, tag or object…",
                    Mode::All => "Search…   > commands   # tags   @ objects   : panels   ? ask",
                })
                .build();
            if opening.is_some() || changed {
                self.selected = 0;
                self.error = None;
                self.entries.clear();
                match api.call(
                    app,
                    m::COMMAND_LIST,
                    json!({"query": self.query, "mode": self.mode.name()}),
                ) {
                    Ok(mut result) => {
                        if let Value::Array(rows) = result["entries"].take() {
                            self.entries = rows;
                        }
                    }
                    Err(error) => self.error = Some(error.message),
                }
            }
            let previous = self.selected;
            if ui.is_key_pressed_with_repeat(Key::DownArrow, true) {
                self.selected = (self.selected + 1).min(self.entries.len().saturating_sub(1));
            } else if ui.is_key_pressed_with_repeat(Key::UpArrow, true) {
                self.selected = self.selected.saturating_sub(1);
            }
            let clicked = self.results(
                ui,
                width,
                opening.is_some() || changed || previous != self.selected,
            );
            let tab = ui.is_key_pressed_with_repeat(Key::Tab, false);
            if let Some(entry) = self.entries.get(self.selected)
                && entry["enabled"].as_bool().unwrap_or(true)
            {
                let fields = fields(entry);
                if (tab || enter || clicked) && !fields.is_empty() {
                    self.form = Some(vec![String::new(); fields.len()]);
                    self.focus = true;
                    self.error = None;
                } else if enter || clicked {
                    self.run(ui, app, api, json!({}));
                }
            }
        }
        if let Some(error) = &self.error {
            ui.separator();
            let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
            ui.text_wrapped(error);
        }
    }

    fn results(&mut self, ui: &Ui, width: f32, reveal: bool) -> bool {
        let row_height = ui.frame_height_with_spacing();
        let height =
            (row_height * theme::PALETTE_ROWS as f32).min(ui.main_viewport().work_size()[1] * 0.38);
        let wide = width >= 540.0;
        let list_width = if wide { width * 0.64 } else { width };
        let mut activated = false;
        theme::fixed_pane(ui, "##palette-results", [list_width, height], || {
                if self.entries.is_empty() {
                    ui.text_disabled("No results");
                }
                // Results all of one kind (`#` tags, `@` objects) leave
                // the kind's chip out (docs/apps/studio/frame.md, "Controls").
                let mut kinds = self.entries.iter().map(|e| field(e, "kind"));
                let first = kinds.next().unwrap_or("");
                let group = if kinds.all(|k| k == first) { first.to_owned() } else { String::new() };
                for (i, entry) in self.entries.iter().enumerate() {
                    if row(ui, entry, i, self.selected == i, &group) {
                        self.focus = true;
                        self.selected = i;
                        self.error = None;
                        activated = ui.is_mouse_double_clicked(MouseButton::Left);
                    }
                    if reveal && self.selected == i && !ui.is_item_visible() {
                        ui.set_scroll_here_y(0.5);
                    }
                }
            });
        if wide {
            ui.same_line();
        }
        let preview_height = if wide {
            height
        } else {
            (row_height * 3.0).min(height)
        };
        let preview_width = if wide {
            (width - list_width - ui.clone_style().item_spacing()[0]).max(1.0)
        } else {
            width
        };
        theme::fixed_pane(ui, "##palette-preview", [preview_width, preview_height], || {
                if let Some(entry) = self.entries.get(self.selected) {
                    ui.text_colored(theme::DIM, field(entry, "kind"));
                    ui.text_wrapped(field(entry, "label"));
                    ui.separator();
                    ui.text_wrapped(field(entry, "detail"));
                    if !entry["enabled"].as_bool().unwrap_or(true) {
                        ui.text_disabled("Unavailable here");
                    }
                }
            });
        ui.separator();
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        ui.text_disabled(
            "Up / Down   Select      Enter   Run      Tab   Arguments      Esc   Close",
        );
        activated
    }

    fn run(&mut self, ui: &Ui, app: &mut App, api: &mut Api, params: Value) {
        let id = &self.entries[self.selected]["id"];
        match api.call(
            app,
            m::COMMAND_RUN,
            json!({
                "id": id, "query": self.query, "mode": self.mode.name(), "params": params
            }),
        ) {
            Ok(_) => {
                ui.close_current_popup();
                api.end_command_bar();
            }
            Err(error) => self.error = Some(error.message),
        }
    }
}

fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("")
}

fn fields(entry: &Value) -> &[Value] {
    entry["fields"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn row(ui: &Ui, entry: &Value, i: usize, selected: bool, group: &str) -> bool {
    let kind = if field(entry, "kind") == group { "" } else { field(entry, "kind") };
    let shortcut = field(entry, "shortcut");
    let label = field(entry, "label");
    let glyph = match field(entry, "kind") {
        "tag" => icon::BOX,
        "placement" | "object" => icon::CROSSHAIR,
        "map" | "level" => icon::MAP,
        "scope" | "panel" => icon::LAYERS,
        "package" => icon::PACKAGE,
        "voice" => icon::SOUND,
        "project" => icon::FOLDER,
        "command" | "method" => icon::ZAP,
        _ => icon::FILE,
    };
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail_width();
    let height = ui.frame_height();
    let clicked = ui
        .selectable_config(format!("##palette-{i}"))
        .size([0.0, height])
        .selected(selected)
        .close_popups(false)
        .allow_double_click(true)
        .build();
    if !ui.is_item_visible() {
        return clicked;
    }
    let text_y = y + (height - ui.text_line_height()) * 0.5;
    let text_color = if entry["enabled"] == false {
        theme::DIM
    } else {
        theme::TEXT
    };
    let draw = ui.get_window_draw_list();
    draw.add_text([x + 2.0, text_y], theme::DIM, glyph);
    let key_x = right - ui.calc_text_size(shortcut)[0] - 3.0;
    let chip_right = key_x - if shortcut.is_empty() { 0.0 } else { 7.0 };
    let chip_x = chip_right - ui.calc_text_size(kind)[0] - 8.0;
    let label_x = x + ui.frame_height();
    if label_x < chip_x - 4.0 {
        let _clip = draw.push_clip_rect([label_x, y], [chip_x - 4.0, y + height], true);
        draw.add_text(
            [label_x, text_y],
            text_color,
            label.lines().next().unwrap_or(""),
        );
    }
    if !kind.is_empty() {
        draw.add_rect(
            [chip_x, text_y],
            [chip_right, text_y + ui.text_line_height()],
            theme::RAISED,
        )
        .rounding(3.0)
        .filled(true)
        .build();
        draw.add_text([chip_x + 4.0, text_y], theme::DIM, kind);
        super::controls::record_chip(kind, group);
    }
    draw.add_text([key_x, text_y], theme::DIM, shortcut);
    clicked
}

fn draw_fields(
    ui: &Ui,
    width: f32,
    entry: &Value,
    fields: &[Value],
    inputs: &mut [String],
    focus: bool,
) -> bool {
    ui.text(field(entry, "label"));
    ui.separator();
    let line = ui.frame_height_with_spacing() + ui.text_line_height_with_spacing();
    let height = (line * fields.len() as f32).min(ui.main_viewport().work_size()[1] * 0.45);
    theme::fixed_pane(ui, "##command-args", [width, height], || {
            for (i, (field_def, input)) in fields.iter().zip(inputs).enumerate() {
                let name = field(field_def, "name");
                let shape = field(field_def, "shape");
                let optional = if field_def["required"] == true {
                    ""
                } else {
                    " (optional)"
                };
                ui.text(format!("{name}{optional}"));
                if focus && i == 0 {
                    ui.set_keyboard_focus_here();
                }
                let example = &field_def["example"];
                let hint = if example.is_null() {
                    shape.to_owned()
                } else {
                    format!(
                        "{shape}   e.g. {}",
                        example
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| example.to_string())
                    )
                };
                ui.set_next_item_width(-1.0);
                ui.input_text(format!("##arg-{name}"), input)
                    .hint(hint)
                    .build();
            }
        });
    let clicked = ui.button("Run");
    ui.same_line();
    ui.text_disabled("Tab  Next argument     Enter  Run     Esc  Back");
    clicked
}

/// Text and enum fields accept unquoted text. Structured values and
/// numbers use JSON literals, including explicit null and the empty string.
fn arguments(fields: &[Value], inputs: &[String]) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    for (spec, input) in fields.iter().zip(inputs) {
        let name = field(spec, "name");
        if input.trim().is_empty() {
            if spec["required"] == true {
                return Err(format!("Enter a value for {name}"));
            }
            continue;
        }
        let shape = field(spec, "shape");
        let scalar = shape.split_whitespace().next().unwrap_or("");
        let literal = match scalar {
            "string" | "path" => serde_json::from_str::<String>(input)
                .unwrap_or_else(|_| input.to_owned())
                .into(),
            _ => match serde_json::from_str(input) {
                Ok(value) => value,
                Err(_)
                    if matches!(
                        scalar,
                        "integer" | "number" | "boolean" | "object" | "array"
                    ) || scalar.starts_with(['[', '{']) =>
                {
                    return Err(format!("{name} expects {shape}"));
                }
                Err(_) => Value::String(input.to_owned()),
            },
        };
        params.insert(name.to_owned(), literal);
    }
    Ok(Value::Object(params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_preserves_string_ids_and_parses_typed_arguments() {
        let fields = [
            json!({"name":"name", "shape":"string", "required":true}),
            json!({"name":"at", "shape":"[x,y,z]", "required":true}),
            json!({"name":"snap", "shape":"boolean", "required":false}),
            json!({"name":"count", "shape":"integer", "required":false}),
        ];
        let args = ["007", "[1,2,3]", "false", ""].map(String::from);
        assert_eq!(
            arguments(&fields, &args).unwrap(),
            json!({"name":"007", "at":[1,2,3], "snap":false})
        );
        assert!(arguments(&fields, &["", "bad", "", ""].map(String::from)).is_err());
        assert!(arguments(&fields, &["007", "bad", "", ""].map(String::from)).is_err());
    }
}
