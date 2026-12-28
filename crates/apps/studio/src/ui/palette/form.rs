//! The command pane's page for a method that asks for something first: a
//! field for each, then Run.
use dear_imgui_rs::Ui;
use serde_json::Value;

use super::rows::{fields, text};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::tips::Tip;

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

pub(super) fn draw(d: &crate::ui::kit::dialog::Body<'_>, ui: &Ui, row: &Value, form: &mut Form, wrong: &str) -> Option<Answer> {
    use crate::ui::kit::dialog::Foot;
    d.body_named("##command-pane-fields", || {
        let mut stated = false;
        for (n, (spec, typed)) in fields(row).iter().zip(&mut form.typed).enumerate() {
            let name = text(spec, "name");
            let needed = spec["required"] == true;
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
            let about = !stated && !wrong.is_empty() && wrong.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == name);
            stated |= about;
            let label = if needed { name.to_owned() } else { format!("{name} (optional)") };
            d.input(&label, &format!("arg-{name}"), Tip::new(name, does), &hint, typed, about.then_some(wrong));
            form.wants = false;
        }
        if !stated && !wrong.is_empty() {
            d.error(wrong);
        }
    });
    let run = Button::new("command-pane-run", "Run", "Runs it with what is typed").tone(Tone::Primary);
    let back = Button::new("command-pane-back", "Back", "Goes back to the results");
    match d.split_buttons(&[(Foot::Other, back), (Foot::Does, run)]) {
        Some(Foot::Other) => Some(Answer::Back),
        Some(Foot::Does) => Some(Answer::Run),
        _ => None,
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
