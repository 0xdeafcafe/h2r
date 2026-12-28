//! The curve editor of a `view=function` data field
//! (docs/apps/studio/rich-editors.md, "Curves"): the row's sparkline and
//! well (its type and output range), and the editor that shows it large
//! with named axes, a cursor readout and the type's handles. The tag and
//! material pages share the same docked [`panel`]. Every `TagDoc`
//! write is a byte write of the same length at the data's start, except
//! a type change, which rebuilds the blob at the new type's length with
//! its defaults (`Function::with_kind`) and resizes the data
//! (`TagAction::ResizeData`); either way it is one undo step, and save
//! and `tag.data` see it as an ordinary edit.
//!
//! The plot is `Function::evaluate` itself (the engine's evaluator,
//! ported), sampled over the input's `[0, 1]`; the agent API's
//! `function.sample` (api/curves.rs) reads the same values.

use std::sync::Arc;

use dear_imgui_rs::{Key, PopupQueryFlags, Ui};
use key_curves::{Curve, Key as Stop, Keyed};
use map::TagId;
use serde_json::{Value, json};
use tags::effects::function::{Function, FunctionType, Set, Tables};
use tags::registry::{Field, Layout};

use super::{Cx, PanelState, Row, write_action};
use crate::app::{Action, TagAction, TagDoc};
use crate::theme;
use crate::ui::kit::{
    bar,
    button::{self, Tool},
    colour::Gradient,
    field::{Combo, Number, Shown},
    form::{self, Settings},
    icon::Icon,
    layout::{self, Area, Dock, Len, Pad, Stick},
    menu::MenuRow,
    number,
    plot::{Canvas, Plot, Point, Stroke},
    tips::{self, Bound, Tip},
    tokens::{size, space},
    touch, words,
};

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
const ENGINE_WAVE: &str = "needs the game's wave tables. The preview gives 0 without them.";
/// The row is a sparkline. The pane also lets the pointer and keys
/// inspect any of the samples, including both ends.
const ROW_COLUMNS: usize = 49;
const PLOT_COLUMNS: usize = 193;
fn plot_size(width: f32) -> [f32; 2] {
    [width.max(1.0), (width * 0.5).clamp(size::DIALOG_LABEL, size::LEFT.1[0])]
}

/// The cursor's readout over the plot: the input and its output.
pub fn readout(x: f32, y: f32) -> String {
    format!("input {x:.3} → output {y:.3}")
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

/// The curve of `f` over the input's `[0, 1]` at the range input `r`,
/// with the two sets faint when the function is ranged. A NaN output
/// (which the engine passes through) leaves a gap.
fn sparkline(origin: [f32; 2], size: [f32; 2], f: &Function, r: f32) {
    let canvas = Canvas { origin, size };
    let dl = theme::paint();
    let curve = |blend, colour| {
        let points: Vec<_> = (0..ROW_COLUMNS)
            .map(|column| {
                let t = column as f32 / (ROW_COLUMNS as f32 - 1.0);
                let value = f.evaluate(t, blend);
                if !value.is_finite() {
                    return [t, value];
                }
                canvas.point([t, value.clamp(0.0, 1.0)])
            })
            .collect();
        Stroke::Segments.draw(&dl, &points, colour, 1.5);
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
        "kv" => return (format!("Key {n} value"), "What the key puts on the output"),
        "kp" => return (format!("Key {n} place"), "The input the key is at"),
        "ks" => return (format!("Key {n} inverse span"), "1 divided by how far it is to the next key"),
        "c" => return (format!("Times {}", ["t\u{b3}", "t\u{b2}", "t", "1"].get(n - 1).copied().unwrap_or("t")), "One number of the cubic"),
        "px" => return (format!("Point {n} across"), "The input the point is at"),
        "py" => return (format!("Point {n} up"), "The output at the point"),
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

/// The open field and its view state.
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
    /// The name and owning element of the field beside the plot.
    pub title: String,
    /// Between the two sets, for the preview only.
    pub blend: f32,
    picked: Option<usize>,
    expanded: [bool; 2],
    problem: Option<String>,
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
            picked: None,
            expanded: [true; 2],
            problem: None,
        }
    }
}

/// A function's field holds the sparkline, type and output range. A press
/// anywhere on it opens the editor, titled with the owning element and the
/// field (`parts[1] › Speed`).
pub(super) fn row(cx: &mut Cx<'_, '_>, at: u32, layout: &Arc<Layout>, r: &Row, f: Function) {
    let ui = cx.ui;
    cx.with_value(at, layout, r, |cx, width| {
        let Some(place) = cx.row else { return };
        let mut row = Dock::new(ui, Area::here(ui, [width, size::field()]));
        let lead = row.cut(layout::Edge::Left, Len::Part { share: 0.35, least: 0.0, most: size::DIAL_ENTRY });
        let words = well_words(&f);
        let facts = cx.facts(r);
        let tip = Tip::new(&r.label, "Opens the curve editor").note(&facts);
        let on = Shown { change: cx.change(r), lead: lead.width(), ..Shown::opens("curve", tip, &words, width) }.show(ui);
        let picture = lead.pad(Pad::all(size::FORM_FIELD));
        if !picture.is_empty() {
            let blend = if f.is_ranged() { 0.5 } else { 0.0 };
            sparkline(picture.corners().0, picture.size(), &f, blend);
        }
        if on.clicked || (cx.form && cx.st.cursor.entering(r.address)) {
            let element = cx.prefix.trim_end_matches('.');
            let title = if element.is_empty() { r.label.clone() } else { format!("{element} › {}", r.label) };
            cx.st.curve = Some(Open::new(cx.tag, r.address, r.field, layout, &title));
        }
        cx.tail(r);
        if !f.kind.is_evaluated() {
            cx.under_note(place, EVALUATED_AS_ZERO, theme::DIM);
        }
    });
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

/// Both screens draw the same pane. Escape belongs to the active editor
/// or popup before it belongs to the curve.
pub fn panel(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    let Some(open) = st.curve.as_mut() else { return };
    let _id = ui.push_id(format!("curve-{}-{}", open.tag.0, open.address).as_str());
    let mut close = ui.is_key_pressed(Key::Escape)
        && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
        && !ui.io().want_text_input()
        && !ui.is_any_item_active();
    layout::column(ui, |column| {
        close |= column.band(size::PANE_TOOLS, |area| heading(ui, area, &open.title)).unwrap_or(false);
    });
    if close {
        st.curve = None;
        return;
    }
    let Ok((_, start, f)) = function(doc, open.tag, open.address) else {
        words::warning(ui, "This field no longer holds a readable curve.");
        return;
    };
    let refusal = doc.refusal(open.tag);
    let off = refusal.or((!f.kind.is_evaluated()).then_some(EVALUATED_AS_ZERO));
    if let Some(reason) = open.problem.as_deref().or(off) {
        let _wrap = ui.push_text_wrap_pos(0.0);
        words::warning(ui, reason);
    }

    layout::column(ui, |column| {
        column.put(|width| plot(ui, width, open, &f));
        column.put(|_| settings(ui, open, actions, start, refusal, off, &f));
    });
}

fn heading(ui: &Ui, area: Area, title: &str) -> bool {
    let area = area.pad(Pad::sides(size::FORM_FIELD, 0.0));
    let mut bar = Dock::new(ui, area);
    let close = bar.right(Len::Is(size::TOOL), |cell| {
        let side = cell.width();
        cell.stick(Stick::Centre, [side; 2]).draw(ui, |_| {
            Tool::new("curve-close", Icon::Close, "Close curve", "Leaves the changes in the tag")
                .side(side).key(Bound::Own("Escape")).show(ui)
        }).unwrap_or(false)
    }).unwrap_or(false);
    let text = bar.rest();
    text.stick(Stick::Left, [text.width(), size::TOOL]).draw(ui, |cell| {
        bar::said(ui, &words::fit_middle(ui, title, cell.width()));
        tips::says(ui, title);
    });
    close
}

fn settings(
    ui: &Ui, open: &mut Open, actions: &mut Vec<Action>, start: u32,
    refusal: Option<&str>, off: Option<&str>, f: &Function,
) {
    let longest = match f.kind {
        FunctionType::LinearKey => "Key 3 inverse span",
        FunctionType::Spline2 => "Point 4 across",
        _ => "Output range",
    };
    let rows = Rows(Settings::new(ui, &[longest, "Colour stops", "Range input"]));
    rows.show(ui, "Type", |width| {
        let tip = Tip::new("Type", "Change the curve and start with its default values").note(type_does(f.kind));
        Combo::new("curve-type", tip, &type_name(f.kind), width).off(refusal).list(ui, || {
            for kind in std::iter::once(f.kind).filter(|k| !TYPES.contains(k)).chain(TYPES) {
                if MenuRow::new(&kind.word(), &type_name(kind)).does(type_does(kind)).radio(kind == f.kind).show(ui)
                    && kind != f.kind && refusal.is_none()
                {
                    open.problem = None;
                    match f.with_kind(kind) {
                        Ok(next) => retype(actions, open, &next),
                        Err(_) => open.problem = Some(change_to_unevaluated(kind)),
                    }
                }
            }
        });
    });
    rows.show(ui, "Ranged", |_| {
        let mut ranged = f.is_ranged();
        let tip = Tip::new("Ranged", "Blend two sets of values using a second input");
        if button::tick(ui, "curve-ranged", &tip, &mut ranged, off) {
            let mut next = f.clone();
            next.flags = (next.flags & !1) | u8::from(ranged);
            write(actions, open, start, &next);
            actions.push(Action::Tag(TagAction::Seal));
        }
    });
    if f.is_ranged() {
        rows.show(ui, "Range input", |width| {
            let tip = Tip::new("Range input", "Preview the blend between the two sets. This value is not saved");
            Number::new("blend", tip, width).step(0.01, 2).ends([0.0, 1.0]).show(ui, &mut open.blend);
            // This drag is local to the plot. Never end another field's undo step.
            number::number_settled();
        });
    }
    if f.is_raw_output() {
        // The range words can be packed ARGB, including NaN bit patterns.
        colour_controls(ui, rows, open, actions, start, off, f);
    } else {
        rows.show(ui, "Output range", |width| {
            let mut next = f.clone();
            let mut edits = Edits::default();
            layout::across(ui, [width, size::field()], &[Len::REST; 2], space::FIELD, |i, cell| {
                edits.number(ui, ["lo", "hi"][i], cell.width(), off, &mut next.range[i]);
            });
            edits.finish(actions, open, start, &next);
        });
    }
    if matches!(f.kind, FunctionType::Constant | FunctionType::Identity) || !f.kind.is_evaluated() {
        return;
    }
    for set in 0..=usize::from(f.is_ranged()) {
        let _set = ui.push_id(set);
        if f.is_ranged() {
            form::band(ui, "curve-set", ["Set 1", "Set 2"][set], "", &mut open.expanded[set]);
            if !open.expanded[set] {
                continue;
            }
        }
        handles(ui, rows, open, actions, start, off, f, set);
    }
}

/// Sky still reaches this entry after drawing its fields. A docked page
/// draws the pane itself, never a second copy over the fields.
pub(super) fn draw(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    if !st.curve_docked {
        panel(ui, doc, st, actions);
    }
}

/// Keep every setting, including the two sets' handles, in one column.
#[derive(Clone, Copy)]
struct Rows(Settings);

impl Rows {
    fn show(self, ui: &Ui, name: &str, body: impl FnOnce(f32)) {
        let row = Area::here(ui, [ui.content_region_avail()[0], Settings::height(1)]);
        let (a, b) = row.corners();
        let id = ui.get_id(name).raw();
        touch::row_light(ui, id, a, b[0]);
        row.draw(ui, |_| self.0.show(ui, name, body));
        touch::row_drawn(ui, id, a, b);
    }
}

fn samples(f: &Function, blend: f32) -> Vec<Point> {
    (0..PLOT_COLUMNS).map(|i| {
        let x = i as f32 / (PLOT_COLUMNS - 1) as f32;
        Point { x, y: f.evaluate(x, blend), ..Point::default() }
    }).collect()
}

/// The line is the evaluator's 0..1 result, before mapping it to the
/// output range. The rows below supply those limits or the colour stops.
fn plot(ui: &Ui, width: f32, open: &mut Open, f: &Function) {
    let points = samples(f, open.blend);
    let mut others = Vec::new();
    if f.is_ranged() {
        for blend in [0.0, 1.0] {
            others.extend(samples(f, blend).into_iter().filter(|p| p.y.is_finite()).map(|p| [p.x, p.y]));
        }
    }
    let said = |i: usize| {
        let p = points[i];
        if !p.y.is_finite() {
            return format!("No output at input {:.3}", p.x);
        }
        let value = readout(p.x, p.y);
        if f.is_raw_output() {
            format!("{value} · #{:08X}", f.output_colour(p.y))
        } else {
            value
        }
    };
    let plot = Plot {
        id: "curve-plot",
        name: &open.title,
        does: "Pick an input to see the output before its range is applied",
        points: &points,
        others: &others,
        level: None,
        ends: Some([0.0, 1.0]),
        value: &|v| format!("{v:.2}"),
        said: &said,
        feet: ["Input 0", "1"],
    };
    let area = Area::here(ui, plot_size(width));
    if let Some(i) = area.draw(ui, |room| plot.show(ui, room.size(), open.picked)).and_then(|hit| hit.picked) {
        open.picked = Some(i);
    }
    layout::column_wide(ui, width, |column| {
        column.space(space::GROUP);
        if let Some(i) = open.picked {
            column.put(|width| words::paragraph(ui, &said(i), theme::DIM, width));
            column.space(space::GROUP);
        }
    });
}

fn gradient(stops: &[u32]) -> Option<Keyed<[f32; 4]>> {
    let last = stops.len().checked_sub(1)?.max(1) as f64;
    let keys = stops.iter().enumerate().map(|(i, &word)| {
        Stop::new(i as f64 / last, super::colour::unpack_argb(word))
    }).collect();
    Curve::new(keys).ok().map(Keyed::Curve)
}

/// Only the colours are editable. Count, spacing and the storage slots
/// are fixed by the header, even when a whole gradient is pasted.
fn colour_controls(
    ui: &Ui,
    rows: Rows,
    open: &Open,
    actions: &mut Vec<Action>,
    start: u32,
    off: Option<&str>,
    f: &Function,
) {
    let (_, stops) = f.colour_stops();
    let Some(mut value) = gradient(&stops) else {
        words::muted(ui, "Direct output without colour stops.");
        return;
    };
    rows.show(ui, "Colour stops", |width| {
        // The kit interpolates the editable stops. Read the packed value
        // through the game's fixed-point sampler, as function.colours does.
        let field = Area::here(ui, [width, size::field()]);
        let left = field.corners().0[0];
        let x = ((ui.io().mouse_pos()[0] - left) / field.width()).clamp(0.0, 1.0);
        let sample = format!("At {x:.3} the game gives #{:08X}", f.output_colour(x));
        let tip = Tip::new("Colour stops", "Edit the colours at their fixed places. Only colour properties use them")
            .note(&sample);
        let hit = Gradient { fixed: true, off, ..Gradient::new("curve-stops", tip, width) }.show(ui, &mut value);
        if hit.changed && off.is_none() && let Some(curve) = value.curve() {
            let mut next = f.clone();
            for (i, key) in curve.keys().iter().enumerate() {
                let word = super::colour::packed_argb(key.value);
                if next.set_colour_stop(i, word).is_err() {
                    return;
                }
            }
            write(actions, open, start, &next);
        }
        if hit.done {
            actions.push(Action::Tag(TagAction::Seal));
        }
    });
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

/// A scrub and a typed value have different end signals. Keep the edit
/// open while the pointer moves, then seal it even on a quiet release.
#[derive(Default)]
struct Edits {
    changed: bool,
    done: bool,
}

impl Edits {
    fn number(&mut self, ui: &Ui, id: &str, width: f32, off: Option<&str>, value: &mut f32) {
        let (name, does) = number_said(id);
        let unit = if matches!(id, "freq" | "phase") { "cycles" } else { "" };
        self.changed |= Number::new(id, Tip::new(&name, does), width)
            .step(0.01, 4).unit(unit).off(off).show(ui, value);
        self.done |= number::number_settled() || ui.is_item_deactivated_after_edit();
    }

    fn finish(self, actions: &mut Vec<Action>, open: &Open, start: u32, f: &Function) {
        if self.changed {
            write(actions, open, start, f);
        }
        if self.done {
            actions.push(Action::Tag(TagAction::Seal));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handles(
    ui: &Ui,
    rows: Rows,
    open: &Open,
    actions: &mut Vec<Action>,
    start: u32,
    off: Option<&str>,
    f: &Function,
    set: usize,
) {
    type Shape = (&'static str, u8, fn(u8) -> String);
    let choice: Option<Shape> = match f.kind {
        FunctionType::Transition => Some(("Shape", 6, shape_name)),
        FunctionType::Periodic => Some(("Wave", 12, wave_name)),
        _ => None,
    };
    if let Some((label, count, name)) = choice {
        let current = f.sub_types[set];
        let needs_tables = |n| f.kind == FunctionType::Periodic && n != 0 && !Tables::procedural().has_wave(n);
        rows.show(ui, label, |width| {
            let tip = Tip::new(label, "Choose the shape of this set");
            Combo::new("curve-selector", tip, &name(current), width).off(off).list(ui, || {
                for sub in 0..count {
                    let does = if needs_tables(sub) { "Needs the game's wave tables" } else { "Use this shape for the set" };
                    if MenuRow::new(&format!("shape-{sub}"), &name(sub)).does(does).radio(sub == current).show(ui)
                        && sub != current && off.is_none()
                    {
                        let mut next = f.clone();
                        next.sub_types[set] = sub;
                        write(actions, open, start, &next);
                        actions.push(Action::Tag(TagAction::Seal));
                    }
                }
            });
        });
        if needs_tables(current) {
            words::wrapped(ui, format!("{} {}", name(current), ENGINE_WAVE));
        }
    }
    let Some(mut values) = f.set_values(set) else { return };
    let mut edits = Edits::default();
    let mut put = |id: &str, value: &mut f32| {
        let (name, _) = number_said(id);
        rows.show(ui, &name, |width| edits.number(ui, id, width, off, value));
    };
    match &mut values {
        Set::Identity | Set::Words(_) => return,
        Set::Transition { from, to } => {
            put("from", from);
            put("to", to);
        }
        Set::Periodic { frequency, phase, minimum, maximum } => {
            put("freq", frequency);
            put("phase", phase);
            put("min", minimum);
            put("max", maximum);
        }
        Set::Linear { slope, intercept } => {
            put("slope", slope);
            put("intercept", intercept);
        }
        Set::LinearKey { base, keys } => {
            put("base", base);
            for (k, key) in keys.iter_mut().enumerate() {
                put(&format!("kv{k}"), &mut key.value);
                put(&format!("kp{k}"), &mut key.position);
                put(&format!("ks{k}"), &mut key.inverse_span);
            }
        }
        Set::Spline { points, coefficients } => {
            for (k, c) in coefficients.iter_mut().enumerate() {
                put(&format!("c{k}"), c);
            }
            if f.kind == FunctionType::Spline2 {
                for (k, p) in points.iter_mut().enumerate() {
                    put(&format!("px{k}"), &mut p[0]);
                    put(&format!("py{k}"), &mut p[1]);
                }
            }
        }
        Set::Exponent { minimum, maximum, power } => {
            put("min", minimum);
            put("max", maximum);
            put("power", power);
        }
    }
    if edits.changed {
        let mut next = f.clone();
        if next.write_set(set, &values).is_err() {
            words::warning(ui, "This set could not be changed.");
            return;
        }
        edits.finish(actions, open, start, &next);
    } else if edits.done {
        actions.push(Action::Tag(TagAction::Seal));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::tag_tests;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::{Condition, WindowFlags};
    use scenario_edit::fixture::{META_FILE, put};
    use tags::registry::Registry;

    #[test]
    fn a_range_edit_adds_the_second_set_and_undo_removes_it() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([400.0, 800.0], 1.0) else { return };
        static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        let registry = REGISTRY.get_or_init(|| {
            let schema = tags::schema::Schema::parse(
                "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0x1 align 1\n",
            ).unwrap();
            let mut defs = tags::defs::Defs::default();
            defs.parse_into("curve", "group weap 0x10\n  0x0 unknown 0x8\n  0x8 data curve align 1 view=function\n").unwrap();
            Registry::build(&schema, &defs)
        });
        let mut map = tag_tests::map_at_end();
        let len = FunctionType::Transition.blob_len().unwrap();
        put(&mut map, META_FILE + 0x1108, len as u32);
        let at = META_FILE + 0x1110;
        map[at..at + len].fill(0);
        map[at] = 2; // Transition
        let dir = std::env::temp_dir().join(format!("h2studio-curve-pane-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(&dir, map, registry);
        let mut state = PanelState::default();
        let tag = tag_tests::weap_id();
        state.open_curve(&app.tags, tag, "curve", "Curve").unwrap();
        let mut draw = |h: &mut Headless, app: &mut crate::App| {
            let mut actions = Vec::new();
            h.draw(|ui| {
                ui.window("Curve pane")
                    .position([0.0, 0.0], Condition::Always)
                    .size([360.0, 780.0], Condition::Always)
                    .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                    .build(|| panel(ui, &app.tags, &mut state, &mut actions));
            }).unwrap();
            for action in actions {
                app.dispatch(action);
            }
        };
        for _ in 0..3 {
            draw(&mut h, &mut app);
        }
        let second = "Set 2###curve-set";
        assert!(h.scene.find(second).is_err());
        let at = h.scene.find("Ranged###curve-ranged").unwrap().1;
        for down in [false, true, false, false] {
            h.mouse(at, down);
            draw(&mut h, &mut app);
        }
        let ranged = |app: &crate::App| function(&app.tags, tag, tag_tests::WEAP + 8).unwrap().2.is_ranged();
        assert!(ranged(&app));
        assert!(h.scene.find(second).is_ok());
        app.dispatch(Action::Undo);
        draw(&mut h, &mut app);
        assert!(!ranged(&app));
        assert!(h.scene.find(second).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn packed_stops_keep_their_bytes_and_places() {
        let words = [0xff80_0001, 0xffaa_bbcc, 0x00ff_0000, 0x8080_8080];
        assert!(gradient(&[]).is_none());
        for n in 1..=4 {
            let value = gradient(&words[..n]).unwrap();
            let keys = value.curve().unwrap().keys();
            assert_eq!(keys.len(), n);
            for (i, key) in keys.iter().enumerate() {
                assert_eq!(key.at, i as f64 / (n - 1).max(1) as f64);
                assert_eq!(super::super::colour::packed_argb(key.value), words[i]);
            }
        }
    }

    #[test]
    fn the_plot_fits_its_panel_and_names_its_axes() {
        assert_eq!(plot_size(320.0), [320.0, 160.0]);
        assert_eq!(plot_size(900.0), [900.0, size::LEFT.1[0]]);
        assert_eq!(plot_size(100.0), [100.0, size::DIALOG_LABEL]);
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
        assert_eq!(number_said("##kp2").0, "Key 3 place");
        assert_eq!(number_said("##c3").0, "Times 1");
    }
}
