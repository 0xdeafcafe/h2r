//! The Effects foot pane gives a stack, its response and the selected point.

use dear_imgui_rs::{Key, MouseButton, Ui};
use std::sync::Arc;
use sound_edit::fx::{Band, BandShape, Chain, Effect, SourceRange, eq_response_db};
use sound_edit::mix::Comparison;

use super::{Held, act, ask, chain, edit, pressed, side};
use crate::app::App;
use crate::app::mixes::{CompareSide, Edit, EffectOp, MixAction, Whose};
use crate::ui::kit::audio::{EqHit, Equaliser, meter};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, drag, menu, row, tabs};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

const STACK: f32 = 296.0;
const POINT: f32 = 272.0;
const LIST: &str = "##sound-effect-menu";
const SHAPES: [BandShape; 3] = [BandShape::Peak, BandShape::LowShelf, BandShape::HighShelf];

type Measurement = (Comparison, [Vec<[f64; 2]>; 2]);

#[derive(Default)]
pub(super) struct Effects {
    scope: Option<Whose>,
    slot: Option<usize>,
    point: Option<usize>,
    cache: Option<((u64, u64, Whose, (u64, u64)), Option<Arc<Measurement>>)>,
    before: bool,
    unmatched: bool,
    /// When a gesture starts an audition, restore the previous repeat mode.
    preview: Option<(u64, bool)>,
    gesture: Option<u64>,
    cancel_drag: bool,
}

struct Stack {
    scope: Whose,
    chain: Chain,
    choices: Vec<(Whose, String)>,
    noise: Result<SourceRange, &'static str>,
    rate: u32,
    end: u64,
    stretch: Option<(u64, u64)>,
    revision: u64,
    pending: bool,
}

impl Stack {
    fn open(app: &App, id: u64, scope: Option<Whose>) -> Option<Self> {
        let mix = app.mixes.get(id).ok()?;
        let project = mix.project();
        let mut choices = Vec::new();
        if let [id] = mix.picked.as_slice()
            && let Ok(clip) = project.clip(*id)
        {
            choices.push((Whose::Clip(*id), clip.name.clone()));
        }
        choices.extend(project.tracks.iter().map(|t| (Whose::Track(t.id), t.name.clone())));
        choices.push((Whose::Mix, "Finished sound".to_owned()));
        let wanted = mix.lane.map(Whose::Track).or_else(|| project.tracks.first().map(|t| Whose::Track(t.id)));
        let exists = |w: &Whose| choices.iter().any(|(s, _)| s == w);
        let scope = scope.filter(exists).or_else(|| wanted.filter(exists)).unwrap_or(Whose::Mix);
        let chain = match scope {
            Whose::Track(track) => &project.track(track).ok()?.effects,
            Whose::Clip(clip) => &project.clip(clip).ok()?.effects,
            Whose::Mix => &project.effects,
        }.clone();
        let noise = noise(app, id);
        let stretch = mix.stretch.as_ref().map(|s| (s.from, s.to));
        Some(Self { scope, chain, choices, noise, rate: project.rate, end: mix.end(), stretch, revision: mix.revision, pending: mix.behind() > 0 || mix.reading() > 0 })
    }

    fn set(&self, index: usize, effect: Effect) -> Edit {
        Edit::Effect { on: self.scope, op: EffectOp::Set { index, effect: Some(effect), on: None } }
    }
}

pub(super) fn noise(app: &App, id: u64) -> Result<SourceRange, &'static str> {
    let mix = app.mixes.get(id).map_err(|_| "Open a sound first")?;
    let stretch = mix.stretch.as_ref().ok_or("Drag over a part where only the noise is heard first")?;
    let clips: Vec<_> = mix.project().tracks.iter()
        .filter(|t| stretch.tracks.contains(&t.id))
        .flat_map(|t| &t.clips)
        .filter(|c| !c.mute && c.at < stretch.to && c.end() > stretch.from)
        .collect();
    let [clip] = clips.as_slice() else { return Err("Pick a stretch of one clip where the noise is heard alone") };
    side::noise(clip, Some(stretch))
}

impl Effects {
    pub(super) fn release(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        if !cx.ui.is_mouse_down(MouseButton::Left) {
            self.gesture = None;
            self.cancel_drag = false;
        }
        if let Some((mix, repeat)) = self.preview
            && (mix != id || !cx.ui.is_mouse_down(MouseButton::Left))
        {
            self.preview = None;
            if cx.app.mix_playing() == Some(mix) {
                cx.app.mix_stop(false);
            }
            if let Ok(doc) = cx.app.mixes.get_mut(mix) {
                doc.repeat = repeat;
            }
        }
    }

    fn hear_drag(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        if self.preview.is_some() || !cx.ui.is_mouse_down(MouseButton::Left) {
            return;
        }
        if cx.app.mix_playing() == Some(id) && !self.before {
            return;
        }
        let Ok(mix) = cx.app.mixes.get_mut(id) else { return };
        let was = mix.repeat;
        mix.repeat = true;
        self.preview = Some((id, was));
        if let Err(why) = cx.app.mix_play(id) {
            cx.app.info(why);
        }
        self.before = false;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let Some(stack) = Stack::open(cx.app, id, self.scope) else { return };
        if self.slot.is_none_or(|n| n >= stack.chain.slots.len()) {
            self.slot = stack.chain.slots.iter().position(|s| matches!(s.effect, Effect::Eq { .. }))
                .or_else(|| (!stack.chain.slots.is_empty()).then_some(0));
            self.point = None;
        }
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let [header, body] = area.rows(&[Len::Is(size::TOOL), Len::REST], space::ICON).try_into().unwrap();
        header.draw(ui, |_| self.header(cx, id, &stack));
        let list = (body.width() * 0.26).min(STACK);
        let point = (body.width() * 0.27).min(POINT);
        let [list, curve, fields] = body.columns(&[Len::Is(list), Len::REST, Len::Is(point)], space::ICON).try_into().unwrap();
        list.scroll(ui, "##sound-effect-list", |_| self.list(cx, id, &stack, list.width()));
        self.inspector(cx, id, &stack, held, curve, fields);
    }

    fn header(&mut self, cx: &mut Cx<'_, '_>, id: u64, stack: &Stack) {
        let ui = cx.ui;
        let exists = stack.chain.active().next().is_some();
        let off = if !exists { Some("Turn on an effect before comparing") } else if stack.pending { Some("The sound is still being worked out") } else if stack.end == 0 { Some("There is no sound to compare") } else { None };
        bar::word(ui, "On");
        bar::next(ui);
        let labels: Vec<_> = stack.choices.iter().map(|(_, label)| label.as_str()).collect();
        let current = stack.choices.iter().position(|(scope, _)| *scope == stack.scope).unwrap_or(0);
        if let Some(next) = Combo::new("sound-effect-scope", Tip::new("On", "Whose effects these are"), labels[current], 120.0).choose(ui, &labels, current) {
            self.scope = Some(stack.choices[next].0);
            self.slot = None;
        }
        bar::gap(ui);
        let mut audition = tabs::named_choices(
            ui, "sound-compare", &["sound-after", "sound-before"],
            &[("After", "Hear this stretch through its effects"), ("Before", "Hear this stretch with these effects bypassed")],
            &[off, off], usize::from(self.before), None,
        ).map(|n| n != 0);
        if off.is_none() && cx.focused && !ui.io().want_text_input() && !ui.io().key_ctrl() && !ui.io().key_super() && pressed(ui, Key::B) {
            audition = Some(!self.before);
        }
        bar::next(ui);
        let mut matched = !self.unmatched;
        let changed = button::check(ui, "sound-same-loudness", &Tip::new("Same loudness for both", "Turn the louder side down to the quieter side for playback"), &mut matched, false, off);
        self.unmatched = !matched;
        if changed && cx.app.mix_playing() == Some(id) {
            audition = audition.or(Some(self.before));
        }
        if let Some(before) = audition {
            let which = if before { CompareSide::Before } else { CompareSide::After };
            match cx.app.mix_compare_with(id, stack.scope, stack.stretch, Some(which), matched) {
                Ok(read) => {
                    self.before = before;
                    if matched && !read.matched {
                        cx.app.info("Both sides need audible sound to match their loudness");
                    }
                }
                Err(why) => cx.app.error(why),
            }
        }
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>, id: u64, stack: &Stack, width: f32) {
        let ui = cx.ui;
        const ROW: f32 = 28.0;
        let apply = |op| Edit::Effect { on: stack.scope, op };
        let group = format!("sound-effects-{id}-{:?}", stack.scope);
        let start = ui.cursor_screen_pos();
        for (n, slot) in stack.chain.slots.iter().enumerate() {
            let (name, does) = chain::words(&slot.effect);
            let note = if slot.on { summary(&slot.effect) } else { "off".to_owned() };
            let key = format!("sound-effects-{n}");
            layout::across(ui, [width, ROW], &[Len::Is(30.0), Len::REST], 0.0, |col, part| {
                if col == 0 {
                    let mut enabled = slot.on;
                    if button::tick(ui, &format!("{key}-on"), &Tip::new(name, "Turn this effect on or off"), &mut enabled, None) {
                        ask(cx, id, apply(EffectOp::Set { index: n, effect: None, on: Some(enabled) }));
                    }
                } else {
                    let hit = Row::new(&key, name).note(&note).does(does).selected(self.slot == Some(n), cx.focused).dim(!slot.on).show_width(ui, part.width());
                    if hit.clicked || hit.opened {
                        self.slot = Some(n);
                        self.point = None;
                    }
                    drag::carry(ui, &hit.at, || drag::Carried {
                        what: drag::Cargo::Entry { of: group.clone(), key: n.to_string() },
                        name: name.to_owned(), icon: Icon::Curve, picture: None, count: 1,
                    });
                    if hit.at.key(ui, Key::Delete) {
                        ask(cx, id, apply(EffectOp::Remove(n)));
                    }
                    if ui.io().key_alt() {
                        let to = if hit.at.key(ui, Key::UpArrow) { n.checked_sub(1) } else if hit.at.key(ui, Key::DownArrow) { Some(n + 1) } else { None };
                        if let Some(to) = to.filter(|&to| to < stack.chain.slots.len()) {
                            ask(cx, id, apply(EffectOp::Move { from: n, to }));
                            self.slot = Some(to);
                        }
                    }
                }
            });
        }
        let end = [start[0] + width, start[1] + ROW * stack.chain.slots.len() as f32];
        if let Some((gap, carry)) = drag::land_between(ui, start, end, ROW, |carried| {
            match &carried.what {
                drag::Cargo::Entry { of, .. } if *of == group => Some(Ok("Move this effect".to_owned())),
                _ => None,
            }
        }) && let drag::Cargo::Entry { key, .. } = carry.what
            && let Ok(from) = key.parse::<usize>()
        {
            let to = gap - usize::from(gap > from);
            if from != to && from < stack.chain.slots.len() && to < stack.chain.slots.len() {
                ask(cx, id, apply(EffectOp::Move { from, to }));
                self.slot = Some(to);
                self.point = None;
            }
        }
        if Button::new("sound-add-effect", "Add an effect", "Add an effect after those above").icon(Icon::Add).show(ui) {
            menu::open_below(ui, LIST, false);
        }
        if let Some(_menu) = menu::popup(ui, LIST) {
            chain::add(cx, id, stack.scope, stack.noise.clone());
        }
    }

    fn inspector(&mut self, cx: &mut Cx<'_, '_>, id: u64, stack: &Stack, held: &mut Held, curve: Area, fields: Area) {
        let ui = cx.ui;
        let window = stack.stretch.unwrap_or((0, stack.end));
        let range = (window.0, window.1.min(window.0.saturating_add(u64::from(stack.rate))));
        let key = (id, stack.revision, stack.scope, range);
        if !ui.is_mouse_down(MouseButton::Left) && !stack.pending && self.cache.as_ref().is_none_or(|(was, _)| *was != key) {
            self.cache = Some((key, cx.app.mix_compare_plot(id, stack.scope, range).ok().map(Arc::new)));
        }
        let measured = self.cache.as_ref().filter(|((mix, revision, scope, span), _)| {
            *mix == id && *scope == stack.scope && *span == range && (*revision == stack.revision || ui.is_mouse_down(MouseButton::Left))
        }).and_then(|(_, data)| data.clone());
        let Some(index) = self.slot else {
            curve.draw(ui, |_| land::say(ui, crate::ui::kit::feedback::Level::Info, "Add an effect to change the sound"));
            return;
        };
        let Some(slot) = stack.chain.slots.get(index) else { return };
        let Effect::Eq { bands } = &slot.effect else {
            curve.scroll(ui, "##sound-effect-settings", |_| chain::parameters(cx, id, stack.scope, index, &slot.effect, held));
            fields.scroll(ui, "##sound-effect-measurements", |_| how_loud(ui, fields.width(), measured.as_deref().map(|(meter, _)| meter)));
            return;
        };
        let nyquist = (f64::from(stack.rate) * 0.49).clamp(20.0, 24_000.0);
        let db_min = bands.iter().map(|b| b.gain_db).fold(-16.0, f64::min);
        let db_max = bands.iter().map(|b| b.gain_db).fold(14.0, f64::max);
        let rate = stack.rate;
        let hertz: Vec<_> = (0..256).map(|n| 10.0 * (nyquist / 10.0).powf(f64::from(n) / 255.0)).collect();
        let db = eq_response_db(bands, rate, &hertz);
        let response: Vec<_> = hertz.into_iter().zip(db).map(|(hz, db)| [hz, db]).collect();
        let points: Vec<_> = bands.iter().map(|b| [b.hz, b.gain_db]).collect();
        let mut next = bands.clone();
        let chart = Equaliser {
            id: "sound-eq",
            range_hz: [10.0, nyquist], range_db: [db_min, db_max], points: &points, response: &response,
            spectra: measured.as_deref().map(|(_, [before, after])| [before.as_slice(), after.as_slice()]),
            selected: self.point, off: if self.cancel_drag { Some("Release the pointer to start a new drag") } else { (!slot.on).then_some("Turn on EQ to adjust its points") },
        };
        let mut gesture = false;
        if self.gesture.is_some() && pressed(ui, Key::Escape) {
            crate::ui::interact::consume_escape();
            if let Some(run) = self.gesture.take() {
                cx.actions.push(act(MixAction::PutBack { mix: id, run }));
                self.cancel_drag = true;
            }
            return;
        }
        match chart.show(ui, curve) {
            Some(EqHit::Pick(n)) => self.point = Some(n),
            Some(EqHit::Move(n, [hz, db])) => {
                self.point = Some(n);
                if let Some(band) = next.get_mut(n) {
                    band.hz = hz;
                    band.gain_db = db;
                    gesture = true;
                    self.hear_drag(cx, id);
                }
            }
            Some(EqHit::Add([hz, gain_db])) => {
                self.point = Some(next.len());
                next.push(Band { shape: BandShape::Peak, hz, gain_db, q: std::f64::consts::FRAC_1_SQRT_2 });
            }
            Some(EqHit::Remove(n)) if n < next.len() => {
                next.remove(n);
                self.point = None;
            }
            _ => {}
        }
        fields.scroll(ui, "##sound-eq-settings", |_| {
            if let Some(n) = self.point.or_else(|| (!next.is_empty()).then_some(0))
                && let Some(band) = next.get_mut(n)
            {
                row::group(ui, &format!("Point {}", n + 1));
                let _disabled = crate::ui::kit::touch::disabled::off(ui, (!slot.on).then_some("Turn on EQ to adjust this point"));
                gesture |= point(cx, id, stack, band, nyquist, fields.width());
            }
            how_loud(ui, fields.width(), measured.as_deref().map(|(meter, _)| meter));
        });
        if next != *bands {
            let run = gesture.then(|| held.run());
            if gesture && ui.is_mouse_down(MouseButton::Left) {
                self.gesture = run;
            }
            cx.actions.push(edit(id, stack.set(index, Effect::Eq { bands: next }), run));
        }
    }
}

fn point(cx: &mut Cx<'_, '_>, id: u64, stack: &Stack, band: &mut Band, hz: f64, width: f32) -> bool {
    let ui = cx.ui;
    let was = band.clone();
    let which = SHAPES.iter().position(|s| *s == band.shape).unwrap_or(0);
    if let Some(next) = land::choice(ui, "sound-eq-shape", Tip::new("Shape", "Choose a bell or a shelf"), &["Bell", "Low shelf", "High shelf"], which) {
        band.shape = SHAPES[next];
    }
    let mut frequency = (band.hz / 1_000.0) as f32;
    if land::number(ui, "sound-eq-at", Tip::new("At", "The point's frequency"), frequency, &mut frequency, |n| {
        n.ends([0.01, (hz / 1_000.0) as f32]).step(0.002, 3).unit("kHz")
    }) {
        band.hz = (f64::from(frequency) * 1_000.0).clamp(10.0, hz);
    }
    let mut db = band.gain_db as f32;
    if land::number(ui, "sound-eq-by", Tip::new("By", "The gain of this point"), db, &mut db, |n| n.ends([-24.0, 24.0]).step(0.1, 1).unit("dB")) {
        band.gain_db = f64::from(db);
    }
    let octaves = |q: f64| 2.0 * (0.5 / q).asinh() / std::f64::consts::LN_2;
    let mut size = octaves(band.q) as f32;
    if land::number(ui, "sound-eq-width", Tip::new("Width", "Frequency range around this point"), size, &mut size, |n| {
        n.ends([octaves(30.0) as f32, octaves(0.1) as f32]).step(0.02, 2).unit("octaves")
    }) {
        band.q = (0.5 / (f64::from(size) * std::f64::consts::LN_2 * 0.5).sinh()).clamp(0.1, 30.0);
    }
    let off = (stack.end == 0).then_some("There is no sound to hear");
    if Button::new("sound-eq-solo", "Hear only this", "Audition the frequencies around this point").width(width).beside_field().off(off).show(ui)
        && let Err(why) = cx.app.mix_hear_band(id, stack.scope, band, stack.stretch)
    {
        cx.app.error(why);
    }
    *band != was
}

fn summary(effect: &Effect) -> String {
    match effect {
        Effect::Eq { bands } => format!("{} points", bands.len()),
        Effect::Compressor { ratio, .. } => format!("{ratio:.1} to 1"),
        Effect::NoiseRemoval { reduce_db, .. } => format!("-{reduce_db:.0} dB"),
        Effect::Limiter { ceiling_dbfs, .. } => format!("{ceiling_dbfs:.1} dB"),
        Effect::Gain { db } => format!("{db:+.1} dB"),
        Effect::Echo { delay_ms, .. } => format!("{delay_ms:.0} ms"),
        Effect::Room { mix, .. } | Effect::Reverb { mix, .. } => format!("{:.0}%", mix * 100.0),
        _ => String::new(),
    }
}

fn how_loud(ui: &Ui, width: f32, measure: Option<&Comparison>) {
    row::group(ui, "How loud");
    for (n, name) in ["Before", "After"].iter().enumerate() {
        let reading = measure.and_then(|m| if n == 0 { m.before.peak_dbfs } else { m.after.peak_dbfs });
        let db = reading.map(|p| p as f32);
        let label = reading.map_or_else(|| "—".to_owned(), |d| format!("{d:.1} dB"));
        layout::across(ui, [width, 20.0], &[Len::Is(52.0), Len::REST, Len::Is(62.0)], space::FIELD, |part, cell| match part {
            0 => bar::word(ui, name),
            1 => meter(ui, &format!("sound-effect-meter-{n}"), [cell.width(), 12.0], db, db),
            _ => bar::word(ui, &label),
        });
    }
}
