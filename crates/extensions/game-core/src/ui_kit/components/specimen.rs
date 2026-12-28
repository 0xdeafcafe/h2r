//! The page a specimen or a layout steps through: the focus moves with up
//! and down. Left and right turn a tab, step a value or move a code's
//! cursor. Up and down change a code's digit, A presses a row that has a
//! press, and B and Back close. A press says what it did. Nothing outside
//! the page changes.

use crate::ui_kit::input::Input;
use crate::ui_kit::page::{Driven, Live, Page, focus_line};
use crate::ui_kit::spec::{Press, RowKind, RowSpec, ScreenSpec};

/// What a step did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Focus(usize),
    /// A value stepped: `label = value`.
    Stepped(String),
    /// A tab selected, from zero.
    Tab(usize),
    /// A row (or a button) pressed.
    Pressed(String),
    /// A code's cursor moved.
    Cursor(usize),
    /// A code's digit changed: the cell and its digit.
    Digit(usize, String),
    Close,
}

/// A page of named states, each a spec.
pub struct Specimen {
    states: Vec<(String, ScreenSpec)>,
}

impl Specimen {
    pub fn new(states: Vec<(String, ScreenSpec)>) -> Specimen {
        Specimen { states }
    }
    pub fn live(self) -> Box<dyn Live> {
        Box::new(Driven::new(self))
    }
}

fn rows(s: &ScreenSpec) -> &[RowSpec] {
    s.dialog.as_ref().map_or(&s.rows, |d| &d.rows)
}

/// Moves the selected style from one tab's label to the next.
fn step_tab(s: &mut ScreenSpec, right: bool) -> Option<Effect> {
    let mut tabs: Vec<_> = s
        .texts
        .iter_mut()
        .filter(|t| t.id.strip_prefix("tab.").is_some_and(|id| id.parse::<usize>().is_ok()))
        .collect();
    let n = tabs.len();
    if n < 2 {
        return None;
    }
    let design = crate::ui_kit::data::active_design();
    let on = design.text_style("text.tab.on").ok()?;
    let off = design.text_style("text.tab").ok()?;
    let current = tabs.iter().position(|t| (t.font, t.colour) == on)?;
    let next = if right { (current + 1) % n } else { (current + n - 1) % n };
    (tabs[current].font, tabs[current].colour) = off;
    (tabs[next].font, tabs[next].colour) = on;
    Some(Effect::Tab(next))
}

/// Steps the focused value row of `s` (its rows and its dialog's).
fn step_value(s: &mut ScreenSpec, right: bool) -> Effect {
    let focus = s.focus;
    let mut line = None;
    let lists: Vec<&mut Vec<RowSpec>> = match &mut s.dialog {
        Some(d) => vec![&mut s.rows, &mut d.rows],
        None => vec![&mut s.rows],
    };
    for rows in lists {
        if let Some(r) = rows.get_mut(focus)
            && let RowKind::Value { values, current } = &mut r.kind
            && values.len() > 1
        {
            let n = values.len();
            *current = if right { (*current + 1) % n } else { (*current + n - 1) % n };
            line = Some(format!("{} = {}", r.label, values[*current]));
        }
    }
    line.map_or(Effect::None, Effect::Stepped)
}

impl Page for Specimen {
    type State = ScreenSpec;
    type Event = Input;
    type Effect = Effect;

    fn step(&self, s: &mut ScreenSpec, input: Input) -> Effect {
        if !s.inputs.contains(&input) {
            return Effect::None;
        }
        if let Some(cells) = s.dialog.as_mut().and_then(|d| d.cells.as_mut())
            && let Some(cursor) = cells.cursor
        {
            match input {
                Input::Left if cursor > 0 => {
                    cells.cursor = Some(cursor - 1);
                    return Effect::Cursor(cursor - 1);
                }
                Input::Right if cursor + 1 < cells.text.len() => {
                    cells.cursor = Some(cursor + 1);
                    return Effect::Cursor(cursor + 1);
                }
                Input::Up | Input::Down => {
                    let d = cells.text[cursor].parse::<u8>().unwrap_or(0);
                    let d = if input == Input::Up { (d + 1) % 10 } else { (d + 9) % 10 };
                    cells.text[cursor] = d.to_string();
                    return Effect::Digit(cursor, cells.text[cursor].clone());
                }
                _ => {}
            }
        }
        let n = rows(s).len();
        match input {
            Input::Up if s.focus > 0 => {
                s.focus -= 1;
                Effect::Focus(s.focus)
            }
            Input::Down if s.focus + 1 < n => {
                s.focus += 1;
                Effect::Focus(s.focus)
            }
            Input::Left | Input::Right => {
                let right = input == Input::Right;
                step_tab(s, right).unwrap_or_else(|| step_value(s, right))
            }
            Input::A => match rows(s).get(s.focus) {
                Some(r) if r.press != Press::Nothing => Effect::Pressed(r.label.clone()),
                Some(_) => Effect::None,
                None => Effect::Pressed("A".into()),
            },
            Input::B | Input::Back => Effect::Close,
            Input::X | Input::Y | Input::Start => Effect::Pressed(format!("{input:?}")),
            _ => Effect::None,
        }
    }

    fn handled(effect: &Effect) -> bool {
        *effect != Effect::None
    }

    fn spec(&self, s: &ScreenSpec) -> ScreenSpec {
        s.clone()
    }

    fn states(&self) -> Vec<(String, ScreenSpec)> {
        self.states.clone()
    }

    fn summary(&self, s: &ScreenSpec) -> String {
        format!("{} | {}", s.title, focus_line(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::{data, views};

    #[test]
    fn turning_a_tab_moves_the_selected_style() {
        let doc = data::require("layout.list.tabs").unwrap();
        let mut page = Specimen::new(views::states_of(&doc).unwrap()).live();
        let on = data::active_design().text_style("text.tab.on").unwrap();
        let selected = |s: ScreenSpec| {
            s.texts
                .into_iter()
                .filter(|t| t.id.starts_with("tab.") && (t.font, t.colour) == on)
                .map(|t| t.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(page.spec()), ["tab.0"]);
        assert_eq!(page.audit_press(Input::Left), Some(true));
        assert_eq!(selected(page.spec()), ["tab.2"]);
        assert_eq!(page.audit_press(Input::Right), Some(true));
        assert_eq!(selected(page.spec()), ["tab.0"]);
    }
}
