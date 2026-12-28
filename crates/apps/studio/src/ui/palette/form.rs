//! The command pane's page for a method that asks for something first: a
//! field for each, then Run.
use dear_imgui_rs::{Key, Ui};
use serde_json::Value;

use super::rows::{fields, text};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::find;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::paragraph;

/// How tall the fields may be before they scroll.
const FIELDS_H: f32 = 360.0;
/// A field: its name over its box, and the space under it.

/// What is typed so far, and whether the first field wants the keyboard.
pub(super) struct Form {
    /// The row it runs, by its place in the list.
    pub row: usize,
    pub typed: Vec<String>,
    wants: bool,
}

impl Form {
    pub fn new(row: usize, count: usize) -> Self {
        Self { row, typed: vec![String::new(); count], wants: true }
    }
}

/// What was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Run,
    Back,
}

/// Two buttons at the right of the window, the first the one Return runs.
pub(super) fn foot(ui: &Ui, buttons: [Button<'_>; 2]) -> Option<usize> {
    let buttons = buttons.map(|b| b.dialog(ui));
    let wide = buttons.map(|b| b.natural(ui).max(size::DIALOG_BUTTON[0]));
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - space::edge();
    ui.set_cursor_screen_pos([x + (room - wide[0] - wide[1] - space::edge()).max(0.0), y]);
    let hit = crate::ui::kit::bar::action_group_spaced(ui, space::edge(), |row| {
        let first = row.show(buttons[0]);
        let second = row.show(buttons[1]);
        if second { Some(1) } else { first.then_some(0) }
    });
    end_at(ui, [x, y + size::dialog_button_height() + space::edge()]);
    hit
}

pub(super) fn draw(ui: &Ui, row: &Value, form: &mut Form, wrong: &str) -> Option<Answer> {
    find::title(ui, Icon::Terminal, text(row, "label"));
    let [x, y] = ui.cursor_screen_pos();
    let wide = ui.content_region_avail()[0];
    let room = wide - 2.0 * space::edge();
    ui.set_cursor_screen_pos([x + space::edge(), y + space::edge()]);
    paragraph(ui, text(row, "detail"), t::DIM, room);
    let top = ui.item_rect_max()[1] + space::edge();
    let of = fields(row);
    let field_h = size::row() + size::field() + space::edge();
    let tall = (of.len() as f32 * field_h).min(FIELDS_H);
    ui.set_cursor_screen_pos([x + space::edge(), top]);
    scroll(ui, "##command-pane-fields", [room, tall], || {
        let [fx, fy] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0];
        for (n, (spec, typed)) in of.iter().zip(&mut form.typed).enumerate() {
            let at = fy + n as f32 * field_h;
            let name = text(spec, "name");
            let needed = spec["required"] == true;
            let words = if needed { name.to_owned() } else { format!("{name}, if you want") };
            ui.set_cursor_screen_pos([fx, at]);
            paragraph(ui, &words, t::LABEL, room);
            ui.set_cursor_screen_pos([fx, at + size::row()]);
            if form.wants && n == 0 {
                ui.set_keyboard_focus_here();
            }
            let example = &spec["example"];
            let hint = match example.as_str() {
                _ if example.is_null() => text(spec, "shape").to_owned(),
                Some(s) => format!("{}   such as {s}", text(spec, "shape")),
                None => format!("{}   such as {example}", text(spec, "shape")),
            };
            let does = if needed { "It cannot run without this" } else { "Left empty, it is not sent" };
            TextField::new(&format!("arg-{name}"), Tip::new(name, does), &hint, room).show(ui, typed);
            if n == 0 && ui.is_item_active() {
                form.wants = false;
            }
        }
        end_at(ui, [fx, fy + of.len() as f32 * field_h]);
    });
    end_at(ui, [x, top + tall]);
    if !wrong.is_empty() {
        ui.set_cursor_screen_pos([x + space::edge(), top + tall]);
        paragraph(ui, wrong, t::ERROR, room);
        let under = ui.item_rect_max()[1] + space::edge();
        end_at(ui, [x, under]);
    }
    let run = Button::new("command-pane-run", "Run", "Runs it with what is typed").tone(Tone::Primary).key(Bound::Own("Return"));
    let back = Button::new("command-pane-back", "Back", "Goes back to the results").key(Bound::Own("Escape"));
    let hit = foot(ui, [run, back]);
    let enter = [Key::Enter, Key::KeypadEnter].into_iter().any(|k| ui.is_key_pressed_with_repeat(k, false));
    match hit {
        Some(1) => Some(Answer::Back),
        Some(_) => Some(Answer::Run),
        None => enter.then_some(Answer::Run),
    }
}

/// Text and enum fields accept unquoted text. Structured values and
/// numbers use JSON literals, including explicit null and the empty string.
pub(super) fn arguments(fields: &[Value], inputs: &[String]) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    for (spec, input) in fields.iter().zip(inputs) {
        let name = text(spec, "name");
        if input.trim().is_empty() {
            if spec["required"] == true {
                return Err(format!("Enter a value for {name}"));
            }
            continue;
        }
        let shape = text(spec, "shape");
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
    use serde_json::json;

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
