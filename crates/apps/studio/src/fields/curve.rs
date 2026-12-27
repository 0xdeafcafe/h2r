//! The curve editor of a `view=function` data field
//! (docs/apps/studio/rich-editors.md, "Curves"): the row's sparkline and
//! well (its type and output range), and the editor that shows it large
//! with named axes, a cursor readout and the type's handles: a panel in the
//! Tags page's aside, or its drawer on a narrow page ([`panel`]), never over
//! the fields that feed it; a dialog elsewhere ([`draw`]).
//! Both read and write the function blob through `TagDoc` alone: every
//! write is a byte write of the same length at the data's start, except
//! a type change, which rebuilds the blob at the new type's length with
//! its defaults (`Function::with_kind`) and resizes the data
//! (`TagAction::ResizeData`); either way it is one undo step, and save
//! and `tag.data` see it as an ordinary edit.
//!
//! The plot is `Function::evaluate` itself (the engine's evaluator,
//! ported), sampled over the input's `[0, 1]`; the agent API's
//! `function.sample` (api/curves.rs) reads the same values.

use crate::ui::controls;
use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};
use map::TagId;
use serde_json::{Value, json};
use tags::effects::function::{Function, FunctionType, Set, Tables};
use tags::registry::{Field, FieldView, Layout};

use super::{Cx, PanelState, Row, write_action};
use crate::app::{Action, TagAction, TagDoc};
use crate::theme;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::colour::{ColourField, Kept};
use crate::ui::kit::field::Shown;
use crate::ui::kit::row::Row as ChoiceRow;
use crate::ui::kit::tips::{self, Bound, Tip};

/// Why a function of a type the engine does not evaluate (6, 8, unknown)
/// is shown only.
pub const EVALUATED_AS_ZERO: &str = "The game evaluates this type as 0.";
/// Why a change to `kind` is not written: the game evaluates it as 0 (or
/// has no layout for it), so there is nothing to rebuild the blob as.
pub fn change_to_unevaluated(kind: FunctionType) -> String {
    format!(
        "The game evaluates the {} type as 0, so a curve is not changed to it.",
        kind.word()
    )
}
/// The second half of a wave's engine-tables sentence.
const ENGINE_WAVE: &str = "needs the engine's tables; it evaluates as 0 without them";
/// The plot's samples, in the row and in the dialog.
const ROW_COLUMNS: usize = 49;
const PLOT_COLUMNS: usize = 193;
/// The row's plot and the dialog's, in points.
const ROW_PLOT: [f32; 2] = [96.0, 26.0];
const PLOT: [f32; 2] = [440.0, 190.0];
/// The axes' names under and beside the editor's plot.
const INPUT: &str = "input";
const OUTPUT: &str = "output";

/// The editor's plot size: the dialog's [`PLOT`]; docked in a panel
/// `avail` wide, what the tick margin `ticks` leaves, half as high, from
/// 96 up to the dialog's height.
pub fn plot_size(docked: bool, avail: f32, ticks: f32) -> [f32; 2] {
    if !docked {
        return PLOT;
    }
    let w = (avail - ticks).max(120.0);
    [w, (w * 0.5).clamp(96.0, PLOT[1])]
}

/// The cursor's readout over the plot: the input and its output.
pub fn readout(x: f32, y: f32) -> String {
    format!("{INPUT} {x:.3} → {OUTPUT} {y:.3}")
}
/// The curve types the type picker offers (the handles' list; identity
/// has no handles and the multi types no evaluator, so none of the three
/// is offered).
const TYPES: [FunctionType; 8] = [
    FunctionType::Constant,
    FunctionType::Transition,
    FunctionType::Periodic,
    FunctionType::Linear,
    FunctionType::LinearKey,
    FunctionType::Spline,
    FunctionType::Spline2,
    FunctionType::Exponent,
];

/// The function blob a `view=function` data field's pair at `address`
/// points at: its byte length, where the bytes start, and the parsed
/// function.
pub fn function(doc: &TagDoc, tag: TagId, address: u32) -> Result<(u32, u32, Function), String> {
    let (n, start) = doc
        .pair(tag, address)
        .ok_or("the data reference is unreadable")?;
    let bytes = doc
        .read(tag, start, n)
        .ok_or("the function's bytes are outside the tag's address space")?;
    Function::parse(&bytes).map(|f| (n, start, f)).map_err(why)
}

/// A parse error in words, without the record-level prefix.
fn why(e: tags::Error) -> String {
    match e {
        tags::Error::Invalid(m) => m.to_owned(),
        e => e.to_string(),
    }
}

/// Why a `view=function` field's data is not shown as a curve: empty,
/// unreadable, or not a function blob.
pub(super) fn not_a_function(doc: &TagDoc, tag: TagId, n: u32, start: u32) -> String {
    if n == 0 {
        return "The data reference is empty.".into();
    }
    match doc.read(tag, start, n) {
        None => "The function's bytes are outside the tag's address space.".into(),
        Some(bytes) => Function::parse(&bytes)
            .err()
            .map_or_else(|| "The data is a function curve.".into(), why),
    }
}

/// The `function` key of a `tag.data` row: `{type, ranged, range,
/// length}`, or null when the data is not a function blob.
pub fn row_json(doc: &TagDoc, tag: TagId, address: u32) -> Value {
    match function(doc, tag, address) {
        Ok((n, _, f)) => json!({
            "type": f.kind.word(),
            "ranged": f.is_ranged(),
            "range": f.range,
            "length": n,
        }),
        Err(_) => Value::Null,
    }
}

/// Screen coordinates shared by function and animation curves.
#[derive(Clone, Copy)]
pub(crate) struct Plot {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub x: [f32; 2],
    pub y: [f32; 2],
}

impl Plot {
    pub(crate) fn point(self, x: f32, y: f32) -> [f32; 2] {
        let fraction = |v: f32, [lo, hi]: [f32; 2]| {
            let (v, lo, hi) = (f64::from(v), f64::from(lo), f64::from(hi));
            ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
        };
        let u = fraction(x, self.x);
        let v = fraction(y, self.y);
        [
            self.origin[0] + self.size[0] * u,
            self.origin[1] + self.size[1] * (1.0 - v),
        ]
    }

    pub(crate) fn delta_y(self, pixels_up: f32) -> f32 {
        let [lo, hi] = self.y.map(f64::from);
        (f64::from(pixels_up / self.size[1]) * (hi - lo)) as f32
    }

    pub(crate) fn background(self, ui: &Ui) {
        ui.get_window_draw_list()
            .add_rect(
                self.origin,
                [self.origin[0] + self.size[0], self.origin[1] + self.size[1]],
                theme::RAISED,
            )
            .filled(true)
            .build();
    }

    pub(crate) fn line(
        self,
        ui: &Ui,
        values: impl IntoIterator<Item = [f32; 2]>,
        colour: [f32; 4],
    ) {
        let dl = ui.get_window_draw_list();
        let mut last = None;
        for [x, y] in values {
            let point = (x.is_finite() && y.is_finite()).then(|| self.point(x, y));
            if let (Some(a), Some(b)) = (last, point) {
                dl.add_line(a, b, colour).thickness(1.5).build();
            }
            last = point;
        }
    }
}

/// The curve of `f` over the input's `[0, 1]` at the range input `r`,
/// with the two sets faint when the function is ranged. A NaN output
/// (which the engine passes through) leaves a gap.
fn plot(ui: &Ui, origin: [f32; 2], size: [f32; 2], f: &Function, r: f32, columns: usize, background: bool) {
    let plot = Plot {
        origin,
        size,
        x: [0.0, 1.0],
        y: [0.0, 1.0],
    };
    if background {
        plot.background(ui);
    }
    let curve = |blend, colour| {
        plot.line(
            ui,
            (0..columns).map(|i| {
                let t = i as f32 / (columns as f32 - 1.0);
                [t, f.evaluate(t, blend)]
            }),
            colour,
        );
    };
    if f.is_ranged() {
        curve(0.0, theme::DIM);
        curve(1.0, theme::DIM);
    }
    curve(r, theme::ACCENT);
}

/// The type's display name (the picker's words).
fn type_name(kind: FunctionType) -> String {
    match kind {
        FunctionType::Identity => "Identity".into(),
        FunctionType::Constant => "Constant".into(),
        FunctionType::Transition => "Transition".into(),
        FunctionType::Periodic => "Periodic".into(),
        FunctionType::Linear => "Linear".into(),
        FunctionType::LinearKey => "Linear key".into(),
        FunctionType::MultiLinearKey => "Multi linear key".into(),
        FunctionType::Spline => "Spline".into(),
        FunctionType::MultiSpline => "Multi spline".into(),
        FunctionType::Exponent => "Exponent".into(),
        FunctionType::Spline2 => "Spline 2".into(),
        FunctionType::Unknown(n) => format!("Unknown ({n})"),
    }
}

/// What a function of type `kind` gives, for its tooltip.
fn type_does(kind: FunctionType) -> &'static str {
    match kind {
        FunctionType::Identity => "The output is the input",
        FunctionType::Constant => "One value, whatever the input",
        FunctionType::Transition => "Goes from one value to another along a shape",
        FunctionType::Periodic => "A wave that repeats",
        FunctionType::Linear => "A straight line",
        FunctionType::LinearKey => "Straight lines through four keys",
        FunctionType::Spline => "A cubic curve",
        FunctionType::Spline2 => "A cubic curve through four points",
        FunctionType::Exponent => "The input to a power, between a least and a most",
        FunctionType::MultiLinearKey | FunctionType::MultiSpline | FunctionType::Unknown(_) => "The game gives 0 for it",
    }
}

/// What the number box `id` holds: its name and what it does. A key's and a
/// point's boxes end in which one it is.
fn number_said(id: &str) -> (String, &'static str) {
    let id = id.trim_start_matches('#');
    let word = id.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = id[word.len()..].parse::<usize>().unwrap_or(0) + 1;
    let (name, does) = match word {
        "lo" => ("Output at 0", "What an output of 0 becomes"),
        "hi" => ("Output at 1", "What an output of 1 becomes"),
        "from" => ("From", "The output where the input is 0"),
        "to" => ("To", "The output where the input is 1"),
        "freq" => ("Frequency", "How many waves there are"),
        "phase" => ("Phase", "How far along the wave it starts"),
        "min" => ("Least", "The lowest it goes"),
        "max" => ("Most", "The highest it goes"),
        "slope" => ("Slope", "How much the output rises as the input goes from 0 to 1"),
        "intercept" => ("Start", "The output where the input is 0"),
        "base" => ("Start", "The output before the first key"),
        "power" => ("Power", "What the input is raised to"),
        "kv" => return (format!("Key {n}: value"), "What the key puts on the output"),
        "kp" => return (format!("Key {n}: place"), "The input the key is at"),
        "ks" => return (format!("Key {n}: one over its length"), "1 divided by how far it is to the next key"),
        "c" => return (format!("Times {}", ["t\u{b3}", "t\u{b2}", "t", "1"].get(n - 1).copied().unwrap_or("t")), "One number of the cubic"),
        "px" => return (format!("Point {n}: across"), "The input the point is at"),
        "py" => return (format!("Point {n}: up"), "The output at the point"),
        _ => ("Number", ""),
    };
    (name.to_owned(), does)
}

/// A shape's name (type 2; names **S**, docs/formats/tags/effects.md).
fn shape_name(sub: u8) -> String {
    [
        "Linear",
        "Square root",
        "Fourth root",
        "Square",
        "Fourth power",
        "Cosine ease",
    ]
    .get(usize::from(sub))
    .map_or_else(|| format!("Shape {sub}"), |s| (*s).into())
}

/// A wave's name (type 3; names **S**); the ones only the engine's own
/// tables hold are named by number.
fn wave_name(sub: u8) -> String {
    match sub {
        0 => "One".into(),
        1 => "Zero".into(),
        2 => "Cosine".into(),
        4 => "Triangle".into(),
        6 => "Sawtooth".into(),
        n => format!("Wave {n}"),
    }
}

/// The open curve dialog.
#[derive(Clone, Debug)]
pub struct Open {
    pub tag: TagId,
    /// The field's address (its data pair).
    pub address: u32,
    /// The field, for the undo step's label.
    pub field: Field,
    /// The struct the field is in (its address and layout), for a type
    /// change's resize.
    element: u32,
    layout: Arc<Layout>,
    /// The row's label, the dialog's title.
    pub title: String,
    /// The range-input slider's place (what the dialog is showing).
    pub blend: f32,
    /// The choice list a row opened (None: the editor itself).
    pick: Option<Pick>,
    /// Why the last choice was not taken.
    problem: Option<String>,
    opening: bool,
}

/// What a choice row in the dialog is listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    /// The curve's type.
    Type,
    /// Set `i`'s wave (periodic) or shape (transition).
    Selector { set: usize },
}

impl Open {
    pub(super) fn new(
        tag: TagId,
        address: u32,
        field: &Field,
        layout: &Arc<Layout>,
        title: &str,
    ) -> Self {
        Self {
            tag,
            address,
            field: field.clone(),
            element: address - field.offset,
            layout: layout.clone(),
            title: title.to_owned(),
            blend: 0.5,
            pick: None,
            problem: None,
            opening: true,
        }
    }
}

/// A function's field holds the sparkline, type and output range. A press
/// anywhere on it opens the editor, titled with the owning element and the
/// field (`parts[1] › Speed`).
pub(super) fn row(cx: &mut Cx<'_, '_>, at: u32, layout: &Arc<Layout>, r: &Row, f: Function) {
    let ui = cx.ui;
    cx.label(at, layout, r);
    let Some(place) = cx.row else { return };
    let width = place.place.w;
    let preview = ROW_PLOT[0].min((width * 0.35).floor());
    let words = well_words(&f);
    let facts = cx.facts(r);
    let tip = Tip::new(&r.label, "Opens the curve editor").note(&facts);
    let on = Shown { change: cx.change(r), lead: preview, ..Shown::opens("curve", tip, &words, width) }.show(ui);
    let origin = on.min.map(|v| v + 2.0);
    let size = [(preview - 4.0).max(1.0), on.max[1] - on.min[1] - 4.0];
    let blend = if f.is_ranged() { 0.5 } else { 0.0 };
    plot(ui, origin, size, &f, blend, ROW_COLUMNS, false);
    if on.clicked || (cx.form && cx.st.cursor.entering(r.address)) {
        let element = cx.prefix.trim_end_matches('.');
        let title = if element.is_empty() { r.label.clone() } else { format!("{element} › {}", r.label) };
        cx.st.curve = Some(Open::new(cx.tag, r.address, r.field, layout, &title));
    }
    cx.tail(r);
    if !f.kind.is_evaluated() {
        cx.under_note(place, EVALUATED_AS_ZERO, theme::DIM);
    }
}

/// A curve row's well: the type, and its output range unless the output
/// is packed colour words.
pub fn well_words(f: &Function) -> String {
    let [lo, hi] = f.range;
    if f.is_raw_output() {
        type_name(f.kind)
    } else {
        format!("{} · {lo:.2} to {hi:.2}", type_name(f.kind))
    }
}

/// Whether a curve editor is open in the panel `st`.
pub fn is_open(st: &PanelState) -> bool {
    st.curve.is_some()
}

/// The curve editor as a panel (the Curve pane beside a tag), never over the
/// fields that feed it: its title the owning element and field
/// (`parts[1] › Speed`), **Close**, then the editor at the panel's width. The page sets [`PanelState::curve_docked`] so the
/// form draws no dialog of it.
pub fn panel(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    let Some(mut open) = st.curve.take() else {
        return;
    };
    open.opening = false;
    let _id = ui.push_id("curve-panel");
    theme::group_header(ui, &open.title);
    if editor(ui, doc, &mut open, actions, true) {
        return;
    }
    st.curve = Some(open);
    ui.separator();
}

/// Draw the open dialog (call once per panel, after its rows, beside the
/// pick dialog: it opens at the panel's ID level). A write is pushed as
/// a same-length byte write at the data's start; a drag is one undo step.
pub(super) fn draw(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    // A page that docks the editor draws it itself ([`panel`]).
    if st.curve_docked {
        return;
    }
    let Some(mut open) = st.curve.take() else {
        return;
    };
    let opening = std::mem::take(&mut open.opening);
    let title = format!("{}###curve", open.title);
    if opening {
        ui.open_popup(&title);
    }
    let mut shown = true;
    let Some(_modal) = crate::ui::kit::dialog::auto_dialog(ui, &title, Some(&mut shown)) else {
        return;
    };
    if editor(ui, doc, &mut open, actions, false) {
        ui.close_current_popup();
    } else {
        st.curve = Some(open);
    }
}

/// The dialog's body: the curve as it stands, or the choice list a row
/// opened. Returns true when the dialog closes.
fn editor(ui: &Ui, doc: &TagDoc, open: &mut Open, actions: &mut Vec<Action>, docked: bool) -> bool {
    let mut done = ui.is_key_pressed(Key::Escape);
    let Some((n, start)) = doc.pair(open.tag, open.address) else {
        ui.text_disabled("The data reference is unreadable.");
        return true;
    };
    let Some(bytes) = doc.read(open.tag, start, n) else {
        ui.text_disabled("The function's bytes are outside the tag's address space.");
        return true;
    };
    let f = match Function::parse(&bytes) {
        Ok(f) => f,
        Err(e) => {
            ui.text_disabled(why(e));
            return true;
        }
    };
    if let Some(pick) = open.pick {
        return choices(ui, open, actions, start, &f, pick) || done;
    }
    if let Some(problem) = &open.problem {
        ui.text_colored(theme::WARN, problem);
    }
    let read_only = doc.refusal(open.tag).is_some() || !f.kind.is_evaluated();
    if let Some(reason) = doc
        .refusal(open.tag)
        .or((!f.kind.is_evaluated()).then_some(EVALUATED_AS_ZERO))
    {
        ui.text_colored(theme::WARN, reason);
    }

    // The plot, its input along the bottom and its output at the side,
    // both named; the tick margin is the labels' own width, so the plot
    // takes what is left of a panel.
    let dl = ui.get_window_draw_list();
    let [lo, hi] = f.range;
    let (top, bottom) = if f.is_raw_output() {
        (1.0, 0.0)
    } else {
        (hi, lo)
    };
    let (top, bottom) = (format!("{top:.2}"), format!("{bottom:.2}"));
    let ticks = ui.calc_text_size(&top)[0].max(ui.calc_text_size(&bottom)[0]).max(ui.calc_text_size(OUTPUT)[0]) + 8.0;
    let size = plot_size(docked, ui.content_region_avail()[0], ticks);
    let origin = ui.cursor_screen_pos();
    ui.dummy(size);
    let hovered = ui.is_item_hovered();
    plot(ui, origin, size, &f, open.blend, PLOT_COLUMNS, true);
    let line = ui.text_line_height();
    let right = origin[0] + size[0] + 6.0;
    dl.add_text([right, origin[1]], theme::DIM, &top);
    dl.add_text([right, origin[1] + (size[1] - line) * 0.5], theme::FAINT, OUTPUT);
    dl.add_text([right, origin[1] + size[1] - line], theme::DIM, &bottom);
    let under = origin[1] + size[1] + 2.0;
    dl.add_text([origin[0], under], theme::DIM, "0");
    let input_w = ui.calc_text_size(INPUT)[0];
    dl.add_text([origin[0] + (size[0] - input_w) * 0.5, under], theme::FAINT, INPUT);
    dl.add_text([origin[0] + size[0] - ui.calc_text_size("1")[0], under], theme::DIM, "1");
    ui.dummy([size[0], line + 4.0]);
    // Under the pointer: the input and what the curve gives for it.
    if hovered {
        let x = ((ui.io().mouse_pos()[0] - origin[0]) / size[0]).clamp(0.0, 1.0);
        let y = f.evaluate(x, open.blend);
        let at = origin[0] + x * size[0];
        dl.add_line([at, origin[1]], [at, origin[1] + size[1]], theme::FAINT).build();
        ui.tooltip_text(readout(x, y));
    }

    // The range input, when the two sets blend.
    if f.is_ranged() {
        ui.text_disabled("Range input");
        ui.same_line();
        let tip = Tip::new("Range input", "Where between the two sets the plot is drawn. Nothing is stored");
        crate::ui::kit::field::Slider::typed(ui, "##blend", tip, &mut open.blend, size[0] * 0.5, [0.0, 1.0],
            dear_imgui_rs::NumericFormat::new("%.2f").expect("a valid float format"), dear_imgui_rs::SliderFlags::empty());
    }

    // The type row and the ranged switch.
    ui.text_disabled("Type");
    ui.same_line();
    if crate::theme::ButtonKind::Secondary.draw_sized(ui, format!("{}##type", type_name(f.kind)), 150.0) {
        open.pick = Some(Pick::Type);
        open.problem = None;
    }
    tips::last(ui, &Tip::new("Type", "Lists the kinds of curve there are").note(type_does(f.kind)));
    ui.same_line();
    let off = theme::off_if(ui, read_only, "Read only: see the note above the plot");
    let mut ranged = f.is_ranged();
    let tip = Tip::new("Ranged", "Has two sets of numbers, and a second input goes from one to the other");
    if button::check(ui, "curve-ranged", &tip, &mut ranged, false, None) {
        let mut next = f.clone();
        next.flags = (next.flags & !1) | u8::from(ranged);
        write(actions, open, start, &next);
        actions.push(Action::Tag(TagAction::Seal));
    }
    drop(off);

    if f.is_raw_output() {
        // Here the range words can be packed ARGB (including NaN bit
        // patterns). Never feed them to float drags.
        colour_controls(ui, open, actions, start, read_only, &f);
    } else {
        ui.text_disabled("Output range");
        for (index, value) in [lo, hi].into_iter().enumerate() {
            ui.same_line();
            let id = ["##lo", "##hi"][index];
            header(ui, open, actions, start, read_only, &f, id, value, |f, v| {
                f.range[index] = v;
            });
        }
    }

    handles(ui, open, actions, start, read_only, &f, 0);
    if f.is_ranged() {
        ui.separator();
        handles(ui, open, actions, start, read_only, &f, 1);
    }
    ui.separator();
    done |= Button::new("curve-close", "Close", "Closes it. What was changed stays").key(Bound::Own("Escape")).show(ui);
    done
}

/// The header selects the stop layout. Only a colour-valued consumer
/// blends these words, so make that interpretation explicit.
fn colour_controls(
    ui: &Ui,
    open: &Open,
    actions: &mut Vec<Action>,
    start: u32,
    read_only: bool,
    f: &Function,
) {
    let (_, stops) = f.colour_stops();
    if stops.is_empty() {
        ui.text_disabled("Direct output, no editable range or colour stops.");
        return;
    }
    ui.text_disabled("Colour stops");
    tips::says(ui, "Click a swatch to edit a colour stop · Only colour properties use these values");
    let [x, y] = ui.cursor_screen_pos();
    let width = PLOT[0];
    let height = 16.0;
    ui.dummy([width, height]);
    let draw = ui.get_window_draw_list();
    // Match function.colours, including the game's fixed-point interpolation.
    for column in 0..128 {
        let left = x + width * column as f32 / 128.0;
        let right = x + width * (column + 1) as f32 / 128.0;
        let c = super::colour::unpack_argb(f.output_colour(column as f32 / 127.0));
        draw.add_rect([left, y], [right, y + height], c).filled(true).build();
    }
    for (i, word) in stops.into_iter().enumerate() {
        let id = format!("curve-stop-{i}");
        let name = format!("Stop {}", i + 1);
        let tip = Tip::new(&name, "A colour the function goes through");
        let of = ColourField::new(&id, tip, width, Kept::Screen).off(read_only.then_some("Read only: see the note above the plot"));
        let (wrote, done) = super::colour::edit(ui, of, FieldView::Argb8, &word.to_le_bytes());
        if let Some(word) = wrote.and_then(|b| b.try_into().ok()).map(u32::from_le_bytes) {
            let mut next = f.clone();
            if next.set_colour_stop(i, word).is_ok() {
                write(actions, open, start, &next);
            }
        }
        if done {
            actions.push(Action::Tag(TagAction::Seal));
        }
    }
}

/// A type change: the blob rebuilt at the new type's length, written as
/// one undo step through `TagDoc::resize_data` (in place when it is no
/// longer than the data's room, else grown; growth off is refused by
/// name and shown as the error).
fn retype(actions: &mut Vec<Action>, open: &Open, f: &Function) {
    actions.push(Action::Tag(TagAction::ResizeData {
        tag: open.tag,
        element: open.element,
        layout: open.layout.clone(),
        field: open.field.offset,
        bytes: f.to_bytes(),
        label: open.field.name.clone(),
    }));
    actions.push(Action::Tag(TagAction::Seal));
}

/// One write of the new function bytes at the data's start, merged by
/// the data's address so one drag is one undo step.
fn write(actions: &mut Vec<Action>, open: &Open, start: u32, f: &Function) {
    actions.push(write_action(
        open.tag,
        start,
        f.to_bytes(),
        &open.field.name,
    ));
}

/// One handle: a number drag that writes set `set`'s typed value with
/// `put` applied to the dragged number. A drag is one undo step.
fn handle(
    ui: &Ui,
    open: &Open,
    actions: &mut Vec<Action>,
    start: u32,
    read_only: bool,
    f: &Function,
    set: usize,
    id: &str,
    v: f32,
    put: &dyn Fn(&mut Set, f32),
) {
    let mut x = v;
    let off = theme::off_if(ui, read_only, "Read only: see the note above the plot");
    if theme::number_f32(ui, id, &mut x, 96.0, 0.01, 4)
    {
        let mut next = f.clone();
        if let Some(mut values) = next.set_values(set) {
            put(&mut values, x);
            let _ = next.write_set(set, &values);
            write(actions, open, start, &next);
        }
    }
    let (name, does) = number_said(id);
    tips::last(ui, &Tip::new(&name, does));
    drop(off);
    if ui.is_item_deactivated_after_edit() {
        actions.push(Action::Tag(TagAction::Seal));
    }
}

/// One header number (the output range): as [`handle`], on the function
/// itself.
fn header(
    ui: &Ui,
    open: &Open,
    actions: &mut Vec<Action>,
    start: u32,
    read_only: bool,
    f: &Function,
    id: &str,
    v: f32,
    put: impl Fn(&mut Function, f32),
) {
    let mut x = v;
    let off = theme::off_if(ui, read_only, "Read only: see the note above the plot");
    if theme::number_f32(ui, id, &mut x, 96.0, 0.01, 3)
    {
        let mut next = f.clone();
        put(&mut next, x);
        write(actions, open, start, &next);
    }
    let (name, does) = number_said(id);
    tips::last(ui, &Tip::new(&name, does));
    drop(off);
    if ui.is_item_deactivated_after_edit() {
        actions.push(Action::Tag(TagAction::Seal));
    }
}

/// The handles of set `set` (0, or 1 under a separator): the wave or
/// shape selector where the type uses one, then the type's own numbers.
fn handles(
    ui: &Ui,
    open: &mut Open,
    actions: &mut Vec<Action>,
    start: u32,
    read_only: bool,
    f: &Function,
    set: usize,
) {
    let _id = ui.push_id(set);
    ui.text_disabled(if set == 0 { "Set 0" } else { "Set 1" });
    match f.kind {
        FunctionType::Transition => selector(ui, open, f, set, read_only, "Shape", shape_name),
        FunctionType::Periodic => selector(ui, open, f, set, read_only, "Wave", wave_name),
        _ => {}
    }
    if f.kind == FunctionType::Periodic
        && !Tables::procedural().has_wave(f.sub_types[set])
        && f.sub_types[set] != 0
    {
        ui.text_disabled(format!("{} {}", wave_name(f.sub_types[set]), ENGINE_WAVE));
    }
    let Some(values) = f.set_values(set) else {
        return;
    };
    let put = |ui: &Ui,
               open: &Open,
               actions: &mut Vec<Action>,
               id: &str,
               v: f32,
               set_word: &dyn Fn(&mut Set, f32)| {
        handle(ui, open, actions, start, read_only, f, set, id, v, set_word)
    };
    match values {
        Set::Identity => ui.text_disabled("The output is the input."),
        Set::Words(_) => {
            if f.kind == FunctionType::Constant {
                ui.text_disabled("The engine reads no word of a constant.");
            }
        }
        Set::Transition { from, to } => {
            put(ui, open, actions, "##from", from, &|s, v| {
                if let Set::Transition { from, .. } = s {
                    *from = v;
                }
            });
            put(ui, open, actions, "##to", to, &|s, v| {
                if let Set::Transition { to, .. } = s {
                    *to = v;
                }
            });
        }
        Set::Periodic {
            frequency,
            phase,
            minimum,
            maximum,
        } => {
            put(ui, open, actions, "##freq", frequency, &|s, v| {
                if let Set::Periodic { frequency, .. } = s {
                    *frequency = v;
                }
            });
            put(ui, open, actions, "##phase", phase, &|s, v| {
                if let Set::Periodic { phase, .. } = s {
                    *phase = v;
                }
            });
            put(ui, open, actions, "##min", minimum, &|s, v| {
                if let Set::Periodic { minimum, .. } = s {
                    *minimum = v;
                }
            });
            put(ui, open, actions, "##max", maximum, &|s, v| {
                if let Set::Periodic { maximum, .. } = s {
                    *maximum = v;
                }
            });
        }
        Set::Linear { slope, intercept } => {
            put(ui, open, actions, "##slope", slope, &|s, v| {
                if let Set::Linear { slope, .. } = s {
                    *slope = v;
                }
            });
            put(ui, open, actions, "##intercept", intercept, &|s, v| {
                if let Set::Linear { intercept, .. } = s {
                    *intercept = v;
                }
            });
        }
        Set::LinearKey { base, keys } => {
            put(ui, open, actions, "##base", base, &|s, v| {
                if let Set::LinearKey { base, .. } = s {
                    *base = v;
                }
            });
            for (k, key) in keys.iter().enumerate() {
                ui.text_disabled(format!("Key {}", k + 1));
                put(
                    ui,
                    open,
                    actions,
                    &format!("##kv{k}"),
                    key.value,
                    &|s, v| {
                        if let Set::LinearKey { keys, .. } = s {
                            keys[k].value = v;
                        }
                    },
                );
                put(
                    ui,
                    open,
                    actions,
                    &format!("##kp{k}"),
                    key.position,
                    &|s, v| {
                        if let Set::LinearKey { keys, .. } = s {
                            keys[k].position = v;
                        }
                    },
                );
                put(
                    ui,
                    open,
                    actions,
                    &format!("##ks{k}"),
                    key.inverse_span,
                    &|s, v| {
                        if let Set::LinearKey { keys, .. } = s {
                            keys[k].inverse_span = v;
                        }
                    },
                );
            }
        }
        Set::Spline {
            points,
            coefficients,
        } => {
            let names = ["t³", "t²", "t", "1"];
            for (k, c) in coefficients.iter().enumerate() {
                put(ui, open, actions, &format!("##c{k}"), *c, &|s, v| {
                    if let Set::Spline { coefficients, .. } = s {
                        coefficients[k] = v;
                    }
                });
                ui.same_line();
                ui.text_disabled(names[k]);
            }
            if f.kind == FunctionType::Spline2 {
                for (k, p) in points.iter().enumerate() {
                    ui.text_disabled(format!("Point {}", k + 1));
                    put(ui, open, actions, &format!("##px{k}"), p[0], &|s, v| {
                        if let Set::Spline { points, .. } = s {
                            points[k][0] = v;
                        }
                    });
                    put(ui, open, actions, &format!("##py{k}"), p[1], &|s, v| {
                        if let Set::Spline { points, .. } = s {
                            points[k][1] = v;
                        }
                    });
                }
            }
        }
        Set::Exponent {
            minimum,
            maximum,
            power,
        } => {
            put(ui, open, actions, "##min", minimum, &|s, v| {
                if let Set::Exponent { minimum, .. } = s {
                    *minimum = v;
                }
            });
            put(ui, open, actions, "##max", maximum, &|s, v| {
                if let Set::Exponent { maximum, .. } = s {
                    *maximum = v;
                }
            });
            put(ui, open, actions, "##power", power, &|s, v| {
                if let Set::Exponent { power, .. } = s {
                    *power = v;
                }
            });
        }
    }
}

/// The wave or shape selector row for `set`: the current name as a
/// button that opens the choice list.
fn selector(
    ui: &Ui,
    open: &mut Open,
    f: &Function,
    set: usize,
    read_only: bool,
    label: &str,
    name: fn(u8) -> String,
) {
    ui.text_disabled(label);
    ui.same_line();
    let off = theme::off_if(ui, read_only, "Read only: see the note above the plot");
    if crate::theme::ButtonKind::Secondary.draw_sized(
        ui,
        format!("{}##{label}-{set}", name(f.sub_types[set])),
        150.0,
    ) {
        open.pick = Some(Pick::Selector { set });
        open.problem = None;
    }
    tips::last(ui, &Tip::new(label, "Lists the forms this kind of curve can take"));
    drop(off);
}

/// A choice list the dialog opened: the type (a pick rebuilds the blob
/// at the new type's length), or set `set`'s wave or shape (a header byte, written in place). Returns
/// true when the dialog closes.
fn choices(
    ui: &Ui,
    open: &mut Open,
    actions: &mut Vec<Action>,
    start: u32,
    f: &Function,
    pick: Pick,
) -> bool {
    let done = ui.is_key_pressed(Key::Escape);
    match pick {
        Pick::Type => {
            let mut list: Vec<FunctionType> = Vec::new();
            if !TYPES.contains(&f.kind) {
                list.push(f.kind);
            }
            list.extend(TYPES);
            for t in list {
                if ChoiceRow::from_label(&format!("{}##type", type_name(t))).list().selected(t == f.kind, true)
                    .does("Draws the function this way, and keeps what values fit").show(ui).clicked
                {
                    open.pick = None;
                    open.problem = None;
                    if t != f.kind {
                        match f.with_kind(t) {
                            Ok(next) => retype(actions, open, &next),
                            Err(_) => open.problem = Some(change_to_unevaluated(t)),
                        }
                    }
                }
            }
        }
        Pick::Selector { set } => {
            let (label, count, name, waves) = match f.kind {
                FunctionType::Transition => ("Shape", 6, shape_name as fn(u8) -> String, false),
                _ => ("Wave", 12, wave_name as fn(u8) -> String, true),
            };
            ui.text_disabled(label);
            for sub in 0..count {
                let words = format!("{}##{label}-{sub}", name(sub));
                let does = format!("Uses this {} for the function", label.to_lowercase());
                let note = if waves && !Tables::procedural().has_wave(sub) { "(engine tables)" } else { "" };
                if ChoiceRow::from_label(&words).list().selected(f.sub_types[set] == sub, true)
                    .does(&does).note(note).show(ui).clicked
                {
                    open.pick = None;
                    open.problem = None;
                    let mut next = f.clone();
                    next.sub_types[set] = sub;
                    write(actions, open, start, &next);
                    actions.push(Action::Tag(TagAction::Seal));
                    return done;
                }
            }
        }
    }
    ui.separator();
    if Button::new("pick-cancel", "Cancel", "Leaves it as it is").key(Bound::Own("Escape")).show(ui) {
        open.pick = None;
        open.problem = None;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Docked, the plot takes what the tick margin leaves of the panel,
    /// half as high, within bounds; as a dialog it keeps its size. The
    /// readout names both axes.
    #[test]
    fn a_docked_plot_fits_its_panel_and_names_its_axes() {
        assert_eq!(plot_size(false, 320.0, 40.0), PLOT);
        assert_eq!(plot_size(true, 320.0, 40.0), [280.0, 140.0]);
        assert_eq!(plot_size(true, 900.0, 40.0), [860.0, PLOT[1]]);
        assert_eq!(plot_size(true, 100.0, 40.0), [120.0, 96.0]);
        assert_eq!(readout(0.25, 1.5), "input 0.250 → output 1.500");
    }

    /// Each number of a function says what it is, and which one of several.
    #[test]
    fn every_number_of_a_function_has_a_name() {
        let ids = ["##lo", "##hi", "##from", "##to", "##freq", "##phase", "##min", "##max", "##slope", "##intercept", "##base", "##power", "##kv0", "##kp0", "##ks0", "##c0", "##px0", "##py0"];
        for id in ids {
            let (name, does) = number_said(id);
            assert!(name != "Number" && !does.is_empty(), "{id}: {name}");
        }
        assert_eq!(number_said("##kp2").0, "Key 3: place");
        assert_eq!(number_said("##c3").0, "Times 1");
    }
}
