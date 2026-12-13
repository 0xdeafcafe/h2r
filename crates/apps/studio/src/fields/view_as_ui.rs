//! The field panel's **View as** menu, a viewed run's summary and the math
//! popover (docs/apps/studio/tag-editing.md, "View as and the math
//! popover"). The numbers and their rules are [`super::view_as`]; this
//! draws them and writes the result through the panel's own edit
//! (`Cx::write`, then a seal), so Apply is one undo step.
use dear_imgui_rs::{ColorPickerFlags, Ui};
use map::FourCC;
use tags::registry::{Field, Hint, Kind};

use super::view_as::{self, Op, ViewAs};
use super::{Cx, view_as_key};
use crate::app::{Action, TagAction};
use crate::theme;

/// The popover's id.
const POPOVER: &str = "##view-math";
/// The popover's body width, in points.
const BODY: f32 = 420.0;
/// The height of the picture, in points.
const PICTURE: f32 = 112.0;
/// The room the derived numbers' labels take.
const LABELS: f32 = 120.0;

impl Cx<'_, '_> {
    fn view_key(&self, f: &Field) -> String {
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        view_as_key(group, &self.prefix, &f.name)
    }

    /// The view chosen for the field, when it still fits the run.
    pub(super) fn chosen_view(&self, f: &Field, count: usize) -> Option<ViewAs> {
        self.st.settings.view_as.get(&self.view_key(f)).copied().filter(|k| k.fits(count))
    }

    fn view_label(chosen: Option<ViewAs>) -> &'static str {
        chosen.map_or("View as", ViewAs::words)
    }

    /// The room the View as button keeps after the run's value.
    pub(super) fn view_menu_width(&self, chosen: Option<ViewAs>) -> f32 {
        crate::ui::controls::menu_width(self.ui, Self::view_label(chosen))
    }

    fn set_view(&mut self, f: &Field, to: Option<ViewAs>) {
        let key = self.view_key(f);
        let changed = match to {
            Some(kind) => self.st.settings.view_as.insert(key, kind) != Some(kind),
            None => self.st.settings.view_as.remove(&key).is_some(),
        };
        self.st.settings_changed |= changed;
    }

    /// After a run's value, on its line when it fits: the **View as**
    /// button (a menu of the views the run fits, then **Math...**), and the
    /// popover, which `open` asks for. `v` is the run as stored.
    pub(super) fn view_as_menu(&mut self, a: u32, f: &Field, v: &[f32], chosen: Option<ViewAs>, mut open: bool) {
        let ui = self.ui;
        let count = v.len();
        let label = Self::view_label(chosen);
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0] - self.trailing;
        let fits = ui.item_rect_max()[0] + crate::ui::controls::menu_width(ui, label) <= right;
        if fits {
            ui.same_line();
            if let Some(_menu) = crate::ui::controls::menu(
                ui,
                label,
                "view-as",
                "Read these numbers as a vector, bounds, a colour or an angle. Kept for this field of every tag of the kind",
            ) {
                if ui.selectable_config("Numbers").selected(chosen.is_none()).build() {
                    self.set_view(f, None);
                }
                ui.separator();
                for kind in ViewAs::options(count) {
                    if ui.selectable_config(kind.words()).selected(chosen == Some(kind)).build() {
                        self.set_view(f, Some(kind));
                    }
                }
                ui.separator();
                if ui.selectable_config("Math...").build() {
                    open = true;
                }
            }
        }
        if open {
            let kind = chosen.or_else(|| match f.kind {
                Kind::Float { hint: Hint::Angle, .. } => Some(ViewAs::Degrees),
                Kind::Float { hint: Hint::Bounds, .. } => Some(ViewAs::Bounds),
                _ if f.axes == ["min", "max"] => Some(ViewAs::Bounds),
                _ => ViewAs::options(count).first().copied(),
            });
            if let Some(kind) = kind {
                self.st.math.insert((self.tag, a), view_as::Draft::new(kind, v.to_vec()));
                ui.open_popup(POPOVER);
            }
        }
        self.math_popover(a, f);
    }

    /// The math popover: the run as its view, derived numbers, a picture,
    /// the operations and Apply.
    fn math_popover(&mut self, a: u32, f: &Field) {
        let ui = self.ui;
        let Some(_popup) = ui.begin_popup(POPOVER) else { return };
        let Some(mut d) = self.st.math.remove(&(self.tag, a)) else { return };
        let locked = f.reserved || self.doc.refusal(self.tag).is_some();
        let mut apply = false;
        let n = d.vals.len();

        ui.text(f.name.replace('_', " "));
        // The view: a chip each, wrapped to the body's width.
        let mut used = 0.0;
        for (i, kind) in ViewAs::options(n).into_iter().enumerate() {
            let w = theme::caption_width(ui, kind.words()) + 2.0 * theme::BADGE_PAD + 4.0;
            if i > 0 && used + w <= BODY {
                ui.same_line_with_spacing(0.0, 4.0);
                used += w;
            } else {
                used = w;
            }
            if theme::filter_chip(ui, None, kind.words(), &format!("math-as-{}", kind.id()), d.kind == kind) {
                d.kind = kind;
                d.message = None;
            }
        }
        if d.kind.is_length() {
            let mut metres = d.metres;
            if theme::checkbox(ui, "Metres##math-metres", &mut metres) {
                d.metres = metres;
            }
            ui.set_item_tooltip(format!("Show lengths in metres: 1 world unit is {} m", view_as::WORLD_UNIT_METRES));
        }

        // The numbers, each under its name.
        let mut shown = d.shown();
        let names = view_as::component_names(d.kind, n);
        let each = (BODY - 4.0 * (n - 1) as f32) / n as f32;
        let x0 = ui.cursor_pos()[0];
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_pos(x0 + i as f32 * (each + 4.0));
            }
            ui.text_disabled(name);
        }
        let speed = if matches!(d.kind, ViewAs::Degrees | ViewAs::Euler) { 0.5 } else { 0.01 };
        if theme::number_row_f32(ui, "##math-values", &mut shown, BODY, speed, 4, false) {
            d.set_shown(&shown);
        }

        // What they read as.
        let shown = d.shown();
        ui.text_disabled(view_as::summary(d.kind, &shown));
        for (label, value) in view_as::derived(d.kind, &shown) {
            ui.text_disabled(&label);
            ui.same_line_with_pos(x0 + LABELS);
            ui.text(&value);
        }
        if matches!(d.kind, ViewAs::Rgb | ViewAs::Rgba) {
            // These are user-selected RGB(A) runs, with alpha last. Keep
            // the pick in the math draft until Apply, like a typed value.
            let mut rgba = [1.0; 4];
            rgba[..n].copy_from_slice(&shown);
            let flags = if d.kind == ViewAs::Rgb {
                ColorPickerFlags::NO_ALPHA
            } else {
                ColorPickerFlags::ALPHA_BAR | ColorPickerFlags::ALPHA_PREVIEW_HALF
            };
            ui.set_next_item_width(210.0);
            if ui.color_picker4_config("##math-colour", &mut rgba)
                .flags(flags | ColorPickerFlags::NO_INPUTS | ColorPickerFlags::NO_SIDE_PREVIEW)
                .build()
            {
                d.set_shown(&rgba[..n]);
            }
        } else {
            let origin = ui.cursor_screen_pos();
            ui.dummy([BODY, PICTURE]);
            draw_picture(ui, d.kind, &shown, origin, [BODY, PICTURE]);
        }

        // The operations.
        ui.separator();
        theme::number_f32(ui, "##math-scale", &mut d.scale, 72.0, 0.01, 3);
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, "Scale##math-scale-go") {
            d.run(&Op::Scale(d.scale));
        }
        ui.set_item_tooltip("Multiply the numbers; bounds and a rect grow about their centre");
        ui.same_line();
        theme::number_f32(ui, "##math-offset", &mut d.offset, 72.0, 0.01, 3);
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, "Offset##math-offset-go") {
            d.run(&Op::Offset(d.offset));
        }
        ui.set_item_tooltip("Add to the numbers: bounds and a rect move, a colour's alpha stays");
        if crate::theme::ButtonKind::Secondary.draw(ui, "Normalise##math-normalise") {
            d.run(&Op::Normalise);
        }
        ui.set_item_tooltip("Vectors to length 1, colours into 0 to 1, angles into half a turn either side");
        if matches!(d.kind, ViewAs::Bounds | ViewAs::Rect) {
            ui.same_line();
            if crate::theme::ButtonKind::Secondary.draw(ui, "Swap min/max##math-swap") {
                d.run(&Op::SwapMinMax);
            }
            ui.set_item_tooltip("Put each min under its max; a rect's negative size positive");
        }
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, "Reset##math-reset") {
            d.reset();
        }
        ui.set_item_tooltip("Back to the field's values");

        ui.text_disabled("An expression per number (empty keeps it): x*2, x+0.5, max(x0, 0), c1");
        for i in 0..n {
            if i > 0 {
                ui.same_line_with_spacing(0.0, 4.0);
            }
            ui.set_next_item_width(each);
            ui.input_text(format!("##math-expr{i}"), &mut d.exprs[i]).hint(names[i].clone()).build();
        }
        if crate::theme::ButtonKind::Secondary.draw(ui, "Run expressions##math-expr-go") {
            let op = Op::Expr(d.exprs.clone());
            d.run(&op);
        }
        if let Some(why) = &d.message {
            ui.text_colored(theme::WARN, why);
        }

        ui.separator();
        {
            let _off = ui.begin_disabled_with_cond(locked || !d.changed());
            if crate::theme::ButtonKind::Primary.draw(ui, "Apply##math-apply") {
                apply = true;
            }
        }
        if locked {
            ui.set_item_tooltip("This tag cannot be written here");
        }
        ui.same_line();
        if crate::theme::ButtonKind::Ghost.draw(ui, "Close##math-close") {
            ui.close_current_popup();
        }
        if apply {
            self.write(a, d.bytes(), &f.name);
            self.actions.push(Action::Tag(TagAction::Seal));
            // The next edit starts from what was written.
            d.original = d.vals.clone();
        }
        self.st.math.insert((self.tag, a), d);
    }
}

/// The popover's picture: an arrow for a vector or quaternion, a box for
/// bounds or a rect, a dial for angles. Drawn in
/// the `size` box at `at`, from values in the units on show.
fn draw_picture(ui: &Ui, kind: ViewAs, v: &[f32], at: [f32; 2], size: [f32; 2]) {
    let dl = ui.get_window_draw_list();
    let end = [at[0] + size[0], at[1] + size[1]];
    dl.add_rect(at, end, theme::INPUT).rounding(6.0).filled(true).build();
    dl.add_rect([at[0] + 0.5, at[1] + 0.5], [end[0] - 0.5, end[1] - 0.5], theme::RULE).rounding(6.0).build();
    let pad = 14.0;
    let centre = [at[0] + size[0] * 0.5, at[1] + size[1] * 0.5];
    let reach = (size[0].min(size[1]) * 0.5 - pad).max(1.0);
    match kind {
        ViewAs::Rgb | ViewAs::Rgba => return, // The picker draws its own preview.
        ViewAs::Vector2 | ViewAs::Vector3 | ViewAs::Vector4 | ViewAs::Quaternion => {
            let (x, y) = if kind == ViewAs::Quaternion {
                // Where the x axis points after the rotation.
                let [qx, qy, qz, qw] = [v[0], v[1], v[2], v[3]];
                (1.0 - 2.0 * (qy * qy + qz * qz), 2.0 * (qx * qy + qw * qz))
            } else {
                (v[0], v[1])
            };
            dl.add_line([at[0] + pad, centre[1]], [end[0] - pad, centre[1]], theme::RULE).build();
            dl.add_line([centre[0], at[1] + pad * 0.5], [centre[0], end[1] - pad * 0.5], theme::RULE).build();
            let top = x.abs().max(y.abs());
            if top > 1e-9 {
                let s = reach / top;
                let tip = [centre[0] + x * s, centre[1] - y * s];
                dl.add_line(centre, tip, theme::TEXT).build();
                let (dx, dy) = (tip[0] - centre[0], tip[1] - centre[1]);
                let len = (dx * dx + dy * dy).sqrt();
                if len > 6.0 {
                    let (ux, uy) = (dx / len, dy / len);
                    for side in [-1.0f32, 1.0] {
                        let head = [tip[0] - ux * 8.0 - uy * 4.0 * side, tip[1] - uy * 8.0 + ux * 4.0 * side];
                        dl.add_line(tip, head, theme::TEXT).build();
                    }
                }
            }
            let note = if kind == ViewAs::Quaternion { "x axis, seen from z" } else { "x, y" };
            dl.add_text([at[0] + 8.0, at[1] + 6.0], theme::FAINT, note);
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
            dl.add_line(p(lx, 0.0), p(hx, 0.0), theme::RULE).build();
            dl.add_line(p(0.0, ly), p(0.0, hy), theme::RULE).build();
            let (a, b) = (p(rx.0.min(rx.1), ry.0.min(ry.1)), p(rx.0.max(rx.1), ry.0.max(ry.1)));
            dl.add_rect([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])], theme::TEXT).build();
            dl.add_circle(p((rx.0 + rx.1) * 0.5, (ry.0 + ry.1) * 0.5), 2.5, theme::DIM).filled(true).build();
            dl.add_text([at[0] + 8.0, at[1] + 6.0], theme::FAINT, "x, y; the cross is the origin");
        }
        ViewAs::Degrees | ViewAs::Radians | ViewAs::Euler => {
            let turn = |x: f32| if kind == ViewAs::Radians { x } else { x.to_radians() };
            let steps = 48;
            for i in 0..steps {
                let (t0, t1) = (i as f32 / steps as f32 * std::f32::consts::TAU, (i + 1) as f32 / steps as f32 * std::f32::consts::TAU);
                let point = |t: f32| [centre[0] + reach * t.cos(), centre[1] - reach * t.sin()];
                dl.add_line(point(t0), point(t1), theme::RULE).build();
            }
            for (i, x) in v.iter().take(3).enumerate() {
                let t = turn(*x);
                let tip = [centre[0] + reach * t.cos(), centre[1] - reach * t.sin()];
                dl.add_line(centre, tip, if i == 0 { theme::TEXT } else { theme::FAINT }).build();
            }
        }
    }
}
