//! The field panel's **View as** items (in a float run's row menu; never a
//! button on the row), a viewed run's summary and the math popover
//! (docs/apps/studio/tag-editing.md, "View as and the math popover").
//! The numbers and their rules are [`super::view_as`]; this
//! draws them and writes the result through the panel's own edit
//! (`Cx::write`, then a seal), so Apply is one undo step.
use crate::ui::kit::words;
use dear_imgui_rs::Ui;
use map::FourCC;
use tags::registry::{Field, Hint, Kind};

use super::view_as::{self, Op, ViewAs};
use super::{Cx, view_as_key};
use crate::app::{Action, TagAction};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::colour::{ColourField, Kept};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::layout::{self, Area, Column, Len};
use crate::ui::kit::{number, popup_anchor};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips;
use tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch;

/// The popover's id.
const POPOVER: &str = "##view-math";

impl Cx<'_, '_> {
    fn view_key(&self, f: &Field) -> String {
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        view_as_key(group, &self.prefix, &f.name)
    }

    /// The view chosen for the field, when it still fits the run.
    pub(super) fn chosen_view(&self, f: &Field, count: usize) -> Option<ViewAs> {
        self.st.settings.view_as.get(&self.view_key(f)).copied().filter(|k| k.fits(count))
    }

    fn set_view(&mut self, f: &Field, to: Option<ViewAs>) {
        let key = self.view_key(f);
        let changed = match to {
            Some(kind) => self.st.settings.view_as.insert(key, kind) != Some(kind),
            None => self.st.settings.view_as.remove(&key).is_some(),
        };
        self.st.settings_changed |= changed;
    }

    /// The row menu's **View as** items for a run of `count` floats at
    /// `a`: **Numbers**, the views the run fits, then **Math...**, which the
    /// run opens when it draws ([`Cx::view_as_popover`]). Kept for this
    /// field of every tag of the kind.
    pub(super) fn view_as_items(&mut self, a: u32, f: &Field, count: usize) {
        let ui = self.ui;
        let chosen = self.chosen_view(f, count);
        let does = "Kept for this field of every tag of the kind";
        if MenuRow::new("view-numbers", "Numbers").does(does).radio(chosen.is_none()).show(ui) {
            self.set_view(f, None);
        }
        for kind in ViewAs::options(count) {
            let id = format!("view-{}", kind.id());
            if MenuRow::new(&id, kind.words()).does(does).radio(chosen == Some(kind)).show(ui) {
                self.set_view(f, Some(kind));
            }
        }
        menu::rule(ui);
        if MenuRow::new("view-math", "Math...").does("Scales, offsets or works out the numbers").show(ui) {
            self.math_asked = Some(a);
        }
    }

    /// After a run's value: the math popover, which `open` asks for (the
    /// summary clicked, or **Math...** in the row menu). `v` is the run as
    /// stored.
    pub(super) fn view_as_popover(&mut self, a: u32, f: &Field, v: &[f32], chosen: Option<ViewAs>, open: bool) {
        let ui = self.ui;
        let count = v.len();
        if open {
            let kind = chosen.or_else(|| match f.kind {
                Kind::Float { hint: Hint::Angle, .. } => Some(ViewAs::Degrees),
                Kind::Float { hint: Hint::Bounds, .. } => Some(ViewAs::Bounds),
                _ if f.axes == ["min", "max"] => Some(ViewAs::Bounds),
                _ => ViewAs::options(count).first().copied(),
            });
            if let Some(kind) = kind {
                self.st.math.insert((self.tag, a), view_as::Draft::new(kind, v.to_vec()));
                popup_anchor::open_popup_below(ui, POPOVER);
            }
        }
        self.math_popover(a, f);
    }

    /// The math popover: the run as its view, derived numbers, a picture,
    /// the operations and Apply.
    fn math_popover(&mut self, a: u32, f: &Field) {
        let ui = self.ui;
        if !ui.is_popup_open(POPOVER) {
            return;
        }
        let Some(draft) = self.st.math.get(&(self.tag, a)) else { return };
        let scale = Button::new("math-scale-go", "Scale", "Multiplies the numbers. Bounds and rectangles grow about their centre").beside_field();
        let offset = Button::new("math-offset-go", "Offset", "Adds to the numbers and leaves colour opacity unchanged").beside_field();
        let button = scale.natural(ui).max(offset.natural(ui));
        // Fit both operations and up to four full numbers. On a smaller
        // display the operations and runs flow onto as many lines as needed.
        let number_w = ui.calc_text_size("-000.0000 rad")[0] + 2.0 * space::edge();
        let count = draft.vals.len().min(4);
        let value_w = (number_w + space::FIELD) * count as f32 - space::FIELD;
        let operation_w = 2.0 * (number_w + button) + 3.0 * space::FIELD;
        let [wide, tall] = ui.main_viewport().work_size();
        let margin = Len::Is(space::edge());
        let room = |total| layout::solve(&[margin, Len::REST, margin], total, 0.0)[1].1.max(1.0);
        let width = (value_w.max(operation_w) + 2.0 * space::edge()).min(room(wide));
        popup_anchor::next_popup_size([width, 0.0], [width, room(tall)]);
        let Some(_popup) = popup_anchor::begin_popup_below(ui, POPOVER) else { return };
        let Some(mut d) = self.st.math.remove(&(self.tag, a)) else { return };
        let locked = f.reserved || self.doc.refusal(self.tag).is_some();
        let length_unit = self.guide(f).and_then(|g| g.unit).and_then(|(unit, _)| super::row::suffix(unit));
        let apply = layout::column(ui, |column| {
            let _wrap = ui.push_text_wrap_pos(0.0);
            column.gap(space::GROUP);
            math_kind(ui, column, f, &mut d);
            column.put(|width| math_values(ui, width, &mut d, length_unit));
            math_preview(ui, column, &mut d);
            column.put(|_| ui.separator());
            column.put(|width| math_operations(ui, width, &mut d, scale, offset, button));
            math_expressions(ui, column, &mut d);
            column.put(|_| ui.separator());
            column.put(|_| math_footer(ui, &d, locked))
        });
        if apply {
            self.write(a, d.bytes(), &f.name);
            self.actions.push(Action::Tag(TagAction::Seal));
            // The next edit starts from what was written.
            d.original = d.vals.clone();
        }
        self.st.math.insert((self.tag, a), d);
    }
}

fn math_kind(ui: &Ui, column: &mut Column<'_>, f: &Field, d: &mut view_as::Draft) {
    column.put(|_| words::wrapped(ui, super::row::label(f)));
    let kinds = ViewAs::options(d.vals.len());
    let labels: Vec<&str> = kinds.iter().map(|k| k.words()).collect();
    let on = kinds.iter().position(|k| *k == d.kind).unwrap_or(usize::MAX);
    let kind = column.put(|width| {
        let view = Combo::new("math-as", Tip::new("View as", "What the numbers are"), d.kind.words(), width);
        view.choose(ui, &labels, on).and_then(|i| kinds.get(i))
    });
    if let Some(kind) = kind {
        d.kind = *kind;
        d.message = None;
    }
    if d.kind.is_length() {
        let does = format!("Shows lengths in metres. 1 world unit is {} m", view_as::WORLD_UNIT_METRES);
        column.put(|_| button::check(ui, "math-metres", &Tip::new("Metres", &does), &mut d.metres, false, None));
    }
}

/// Four columns at most. A narrower pane wraps at the form's number width.
fn math_tiles(ui: &Ui, width: f32, tall: f32, count: usize, draw: impl FnMut(usize, Area)) {
    let four = layout::solve(&[Len::REST; 4], width, space::FIELD);
    let least = four.iter().map(|&(_, width)| width).fold(f32::INFINITY, f32::min);
    layout::tiles(ui, width, [least.max(size::VALUE_ROW_INLINE), tall], space::FIELD, count, draw);
}

fn math_values(ui: &Ui, width: f32, d: &mut view_as::Draft, length_unit: Option<&'static str>) {
    let mut shown = d.shown();
    let names = view_as::component_names(d.kind, shown.len());
    let unit = match d.kind {
        ViewAs::Degrees | ViewAs::Euler => Some("°"),
        ViewAs::Radians => Some("rad"),
        kind if kind.is_length() && d.metres => Some("m"),
        kind if kind.is_length() => length_unit,
        _ => None,
    };
    let _draft_numbers = number::sheet_numbers(unit, None);
    let speed = if matches!(d.kind, ViewAs::Degrees | ViewAs::Euler) { 0.5 } else { 0.01 };
    let line = ui.text_line_height();
    let mut edited = false;
    math_tiles(ui, width, line + space::GROUP + size::field(), shown.len(), |i, tile| {
        let mut cell = layout::Dock::new(ui, tile);
        cell.gap(space::GROUP);
        cell.top(line, |name| {
            let text = words::fit(ui, &names[i], name.width());
            words::coloured(ui, theme::FAINT, text);
        });
        cell.fill(|value| {
            let id = format!("##math-values-{i}");
            edited |= tips::told(
                ui, number::number_f32(ui, &id, &mut shown[i], value.width(), speed, 4),
                "Drag a number or type it. The tag keeps its own units",
            );
        });
    });
    if edited {
        d.set_shown(&shown);
    }
}

fn math_preview(ui: &Ui, column: &mut Column<'_>, d: &mut view_as::Draft) {
    let shown = d.shown();
    column.put(|_| words::wrapped(ui, view_as::summary(d.kind, &shown)));
    for (label, value) in view_as::derived(d.kind, &shown) {
        column.put(|_| crate::ui::kit::row::facts::kv(ui, &label, &value));
    }
    if matches!(d.kind, ViewAs::Rgb | ViewAs::Rgba) {
        column.put(|width| math_colour(ui, width, d, &shown));
    } else {
        column.band(size::DIALOG_LABEL, |area| draw_picture(ui, d.kind, &shown, area));
    }
}

fn math_colour(ui: &Ui, width: f32, d: &mut view_as::Draft, shown: &[f32]) {
    // Keep the pick in the math draft until Apply, like a typed value.
    let mut rgba = [1.0; 4];
    rgba[..shown.len()].copy_from_slice(shown);
    let strong = rgba[..3].iter().copied().fold(1.0, f32::max);
    let tip = Tip::new("Colour", "Picks the numbers as a colour");
    let field = ColourField::new("math-colour", tip, width, Kept::Screen).strong(strong);
    let hit = if d.kind == ViewAs::Rgb {
        let mut rgb = [rgba[0], rgba[1], rgba[2]];
        let hit = field.show(ui, &mut rgb);
        rgba[..3].copy_from_slice(&rgb);
        hit
    } else {
        field.show(ui, &mut rgba)
    };
    if hit.changed {
        d.set_shown(&rgba[..shown.len()]);
    }
}

fn math_operations(ui: &Ui, width: f32, d: &mut view_as::Draft, scale: Button<'_>, offset: Button<'_>, button: f32) {
    let gap = space::FIELD;
    let height = size::field();
    let _numbers = number::sheet_numbers(None, None);
    layout::tiles(ui, width, [size::VALUE_ROW_INLINE + gap + button, height], gap, 2, |i, tile| {
        let (id, value, does, action) = if i == 0 {
            ("##math-scale", &mut d.scale, "Multiply each value by this factor", scale)
        } else {
            ("##math-offset", &mut d.offset, "Add this amount to each value", offset)
        };
        let mut pressed = false;
        layout::across(ui, tile.size(), &[Len::REST, Len::Is(button)], gap, |n, cell| {
            if n == 0 {
                tips::told(ui, number::number_f32(ui, id, value, cell.width(), 0.01, 3), does);
            } else {
                pressed = action.width(cell.width()).show(ui);
            }
        });
        if pressed {
            d.run(&if i == 0 { Op::Scale(d.scale) } else { Op::Offset(d.offset) });
        }
    });
    layout::column(ui, |column| {
        column.space(space::GROUP);
        column.put(|_| {
            bar::action_group_spaced(ui, space::WORD, |row| {
                if row.show(Button::new("math-normalise", "Normalise", "Vectors to length 1, colours into 0 to 1, angles into half a turn either side").beside_field()) {
                    d.run(&Op::Normalise);
                }
                if matches!(d.kind, ViewAs::Bounds | ViewAs::Rect)
                    && row.show(Button::new("math-swap", "Swap min/max", "Puts each min under its max, and makes a rect's negative size positive").beside_field())
                {
                    d.run(&Op::SwapMinMax);
                }
                if row.show(Button::new("math-reset", "Reset", "Goes back to the field's values").beside_field()) {
                    d.reset();
                }
            });
        });
    });
}

fn math_expressions(ui: &Ui, column: &mut Column<'_>, d: &mut view_as::Draft) {
    column.put(|_| words::wrapped(ui, "Leave an expression blank to keep that value. Try x*2 or max(x0, 0)."));
    let names = view_as::component_names(d.kind, d.vals.len());
    column.put(|width| {
        math_tiles(ui, width, size::field(), names.len(), |i, cell| {
            let name = &names[i];
            TextField::new(&format!("math-expr{i}"), Tip::new(name, "Expression for this value"), name, cell.width())
                .show(ui, &mut d.exprs[i]);
        });
    });
    column.put(|_| {
        if Button::new("math-expr-go", "Run expressions", "Works out each number that has an expression").beside_field().show(ui) {
            let op = Op::Expr(d.exprs.clone());
            d.run(&op);
        }
    });
    if let Some(why) = &d.message {
        column.put(|_| words::warning(ui, why));
    }
}

fn math_footer(ui: &Ui, d: &view_as::Draft, locked: bool) -> bool {
    let why = if locked {
        Some("This tag cannot be written here")
    } else if !d.changed() {
        Some("The values match the tag")
    } else {
        None
    };
    bar::action_group_spaced(ui, space::WORD, |row| {
        let apply = row.show(Button::new("math-apply", "Apply", "Writes the numbers as one undo step").tone(Tone::Primary).off(why));
        if row.show(Button::new("math-close", "Close", "Closes without applying any more changes")) {
            ui.close_current_popup();
        }
        apply
    })
}

/// The popover's picture: an arrow for a vector or quaternion, a box for
/// bounds or a rect, a dial for angles. Drawn in
/// its area, from values in the units on show.
fn draw_picture(ui: &Ui, kind: ViewAs, v: &[f32], area: Area) {
    let dl = ui.get_window_draw_list();
    let (at, end) = area.corners();
    let size = area.size();
    let paint = theme::paint();
    touch::fill(&paint, at, end, theme::WELL);
    touch::line(&paint, at, end, theme::RULE);
    let caption = |words: &str| touch::text(ui, &paint, at[0] + 8.0, at[1] + 4.0, size::FIELD, size[0] - 16.0, theme::DIM, words);
    let pad = 14.0;
    let centre = [at[0] + size[0] * 0.5, at[1] + size[1] * 0.5];
    let reach = (size[0].min(size[1]) * 0.5 - pad).max(1.0);
    match kind {
        ViewAs::Rgb | ViewAs::Rgba => {} // The picker draws its own preview.
        ViewAs::Vector2 | ViewAs::Vector3 | ViewAs::Vector4 | ViewAs::Quaternion => {
            let (x, y) = if kind == ViewAs::Quaternion {
                // Where the x axis points after the rotation.
                let [qx, qy, qz, qw] = [v[0], v[1], v[2], v[3]];
                (1.0 - 2.0 * (qy * qy + qz * qz), 2.0 * (qx * qy + qw * qz))
            } else {
                (v[0], v[1])
            };
            dl.add_line([at[0] + pad, centre[1]], [end[0] - pad, centre[1]], theme::ink(theme::RULE_STRONG)).build();
            dl.add_line([centre[0], at[1] + pad * 0.5], [centre[0], end[1] - pad * 0.5], theme::ink(theme::RULE_STRONG)).build();
            let top = x.abs().max(y.abs());
            if top > 1e-9 {
                let s = reach / top;
                let tip = [centre[0] + x * s, centre[1] - y * s];
                dl.add_line(centre, tip, theme::ink(theme::TEXT)).build();
                let (dx, dy) = (tip[0] - centre[0], tip[1] - centre[1]);
                let len = (dx * dx + dy * dy).sqrt();
                if len > 6.0 {
                    let (ux, uy) = (dx / len, dy / len);
                    for side in [-1.0f32, 1.0] {
                        let head = [tip[0] - ux * 8.0 - uy * 4.0 * side, tip[1] - uy * 8.0 + ux * 4.0 * side];
                        dl.add_line(tip, head, theme::ink(theme::TEXT)).build();
                    }
                }
            }
            let note = if kind == ViewAs::Quaternion { "x axis, seen from z" } else { "x, y" };
            caption(note);
        }
        ViewAs::Bounds | ViewAs::Rect => {
            // The x and y ranges, as (low, high).
            let (rx, ry) = if kind == ViewAs::Rect {
                ((v[0], v[0] + v[2]), (v[1], v[1] + v[3]))
            } else if v.len() >= 4 {
                ((v[0], v[1]), (v[2], v[3]))
            } else {
                ((v[0], v[1]), (-0.5, 0.5))
            };
            let (lx, hx) = (rx.0.min(rx.1).min(0.0), rx.0.max(rx.1).max(0.0));
            let (ly, hy) = (ry.0.min(ry.1).min(0.0), ry.0.max(ry.1).max(0.0));
            let s = ((size[0] - 2.0 * pad) / (hx - lx).max(1e-6)).min((size[1] - 2.0 * pad) / (hy - ly).max(1e-6));
            let origin = [at[0] + pad - lx * s, end[1] - pad + ly * s];
            let p = |x: f32, y: f32| [origin[0] + x * s, origin[1] - y * s];
            dl.add_line(p(lx, 0.0), p(hx, 0.0), theme::ink(theme::RULE_STRONG)).build();
            dl.add_line(p(0.0, ly), p(0.0, hy), theme::ink(theme::RULE_STRONG)).build();
            let (a, b) = (p(rx.0.min(rx.1), ry.0.min(ry.1)), p(rx.0.max(rx.1), ry.0.max(ry.1)));
            let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
            touch::line(&paint, low, high, theme::TEXT);
            let [x, y] = p((rx.0 + rx.1) * 0.5, (ry.0 + ry.1) * 0.5);
            touch::fill(&paint, [x - 2.0, y - 2.0], [x + 2.0, y + 2.0], theme::DIM);
            caption("x, y; the cross is the origin");
        }
        ViewAs::Degrees | ViewAs::Radians | ViewAs::Euler => {
            let turn = |x: f32| if kind == ViewAs::Radians { x } else { x.to_radians() };
            let steps = 48;
            for i in 0..steps {
                let (t0, t1) = (i as f32 / steps as f32 * std::f32::consts::TAU, (i + 1) as f32 / steps as f32 * std::f32::consts::TAU);
                let point = |t: f32| [centre[0] + reach * t.cos(), centre[1] - reach * t.sin()];
                dl.add_line(point(t0), point(t1), theme::ink(theme::RULE_STRONG)).build();
            }
            for (i, x) in v.iter().take(3).enumerate() {
                let t = turn(*x);
                let tip = [centre[0] + reach * t.cos(), centre[1] - reach * t.sin()];
                dl.add_line(centre, tip, theme::ink(if i == 0 { theme::TEXT } else { theme::FAINT })).build();
            }
        }
    }
}
