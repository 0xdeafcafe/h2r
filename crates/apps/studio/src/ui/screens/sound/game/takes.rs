//! Measured waveforms and the last draws from a paired-game preview.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

use dear_imgui_rs::Ui;
use map::TagId;

use super::{Game, report, target};
use crate::app::App;
use crate::app::mixes::TakeMeasure;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{waveform, words};
use crate::ui::shell::Cx;

const TAKE_ROW: f32 = 34.0;
const WAVE_POINTS: usize = 144;

#[derive(Default)]
pub(super) struct Takes {
    key: Option<(u64, TagId, usize)>,
    measured: BTreeMap<usize, RetailTake>,
    unavailable: BTreeSet<usize>,
}

#[derive(Default)]
pub(super) struct DraftTakes {
    key: Option<(u64, u64)>,
    measured: BTreeMap<Option<u64>, RetailTake>,
    reader: Option<(Option<u64>, TakeMeasure)>,
}

impl DraftTakes {
    fn step(&mut self, app: &App, id: u64, revision: u64, spans: &[(Option<u64>, Range<u64>)]) {
        if self.key != Some((id, revision)) {
            *self = Self { key: Some((id, revision)), ..Self::default() };
        }
        if self.reader.is_none()
            && let Some((take, span)) = spans.iter().find(|(take, _)| !self.measured.contains_key(take))
            && let Some(reader) = app.mix_game_measure_take(id, span.start, span.end, WAVE_POINTS)
        {
            self.reader = Some((*take, reader));
        }
        if let Some((take, reader)) = &mut self.reader {
            if let Some((peaks, level)) = reader.step() {
                self.measured.insert(*take, RetailTake {
                    length: level.frames as f64 / f64::from(level.rate),
                    loudness: (level.lufs > audio::meter::SILENCE_DB).then_some(level.lufs),
                    peaks,
                });
                self.reader = None;
            }
            crate::perf::keep_drawing("Sound takes");
        }
    }
}

struct RetailTake {
    length: f64,
    loudness: Option<f64>,
    peaks: Vec<[i16; 2]>,
}

#[derive(Default)]
pub(super) struct Plays {
    key: Option<(u64, String)>,
    last: Option<u64>,
    takes: VecDeque<(usize, usize)>,
}

impl Plays {
    fn read(&mut self, world: u64, tag: &str, observed: Option<(u64, usize, usize)>) {
        if !self.key.as_ref().is_some_and(|(level, name)| *level == world && name == tag) {
            *self = Self { key: Some((world, tag.to_owned())), ..Self::default() };
        }
        if let Some((job, range, take)) = observed
            && self.last.is_none_or(|last| job > last)
        {
            self.last = Some(job);
            self.takes.push_back((range, take));
            if self.takes.len() > 8 {
                self.takes.pop_front();
            }
        }
    }

    fn show(&self, range: usize, take: usize) -> (String, String) {
        let draws = self.takes.iter().filter(|(r, _)| *r == range).collect::<Vec<_>>();
        if draws.is_empty() {
            return (String::new(), String::new());
        }
        let count = draws.iter().filter(|(_, chosen)| *chosen == take).count();
        let dots = draws.iter().map(|(_, chosen)| if *chosen == take { "•" } else { "·" }).collect::<Vec<_>>().join(" ");
        (format!("{:.0}%", 100.0 * count as f64 / draws.len() as f64), dots)
    }
}

impl Game {
    pub(in crate::ui::screens::sound) fn takes(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Some(target) = target(cx.app, id) else { return };
        let own = cx.app.mix_own(id);
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let project = mix.project().clone();
        let revision = mix.revision;
        let labels = if target.labels.is_empty() { Vec::new() } else { project.label_spans(&target.labels).unwrap_or_default() };
        let retail = own.as_ref().and_then(|o| o.info.ranges.get(target.range).map(|takes| (o.tag, takes.clone())));
        let end = cx.app.mix_game_mix_end(id).unwrap_or_else(|| project.end());
        let spans = if labels.is_empty() && end > 0 {
            vec![(None, 0..end)]
        } else {
            labels.iter().map(|(label, span)| (Some(label.id), span.clone())).collect()
        };
        self.draft.step(cx.app, id, revision, &spans);
        let plays = &mut self.views.entry(id).or_default().plays;
        plays.read(cx.app.session.world_rev(), &target.tag, cx.app.mix_game_observed_take(id));
        if let Some((tag, permutations)) = &retail
            && labels.is_empty()
        {
            let key = (cx.app.session.world_rev(), *tag, target.range);
            if self.takes.key != Some(key) {
                self.takes = Takes { key: Some(key), ..Takes::default() };
            }
            let unread = |n: &usize| !self.takes.measured.contains_key(n) && !self.takes.unavailable.contains(n)
                && (*n != target.permutation || end == 0);
            if let Some(n) = (0..permutations.len()).find(unread) {
                match cx.app.sound_clip(*tag, target.range, n) {
                    Ok(pcm) => {
                        self.takes.measured.insert(n, measure(&pcm.pcm, pcm.channels, pcm.rate));
                        crate::perf::keep_drawing("Sound takes");
                    }
                    Err(why) if crate::app::art_reads::is_reading(&why.to_string()) => {}
                    Err(_) => {
                        self.takes.unavailable.insert(n);
                        crate::perf::keep_drawing("Sound takes");
                    }
                }
            }
        }
        let mut heard = None;
        let mut mark = None;
        Area::here(ui, cx.room).scroll(ui, "##sound-game-takes", |col| {
            col.band(size::ROW, |area| take_headings(ui, area));
            if !labels.is_empty() {
                for (n, (label, span)) in labels.iter().enumerate() {
                    let name = if label.text.is_empty() { format!("Take {}", n + 1) } else { label.text.clone() };
                    let length = f64::from(project.rate);
                    let length = format!("{:.2} s", (span.end - span.start) as f64 / length);
                    let key = format!("sound-game-label-take-{}", label.id);
                    let (often, history) = plays.show(target.range, target.permutation + n);
                    let take = self.draft.measured.get(&Some(label.id));
                    let loudness = loudness(take);
                    let peaks = peaks(take);
                    col.band(TAKE_ROW, |area| {
                        if take_row(ui, area, &key, &name, peaks, &length, &loudness, &often, &history, false) {
                            mark = Some(span.clone());
                        }
                    });
                }
            } else if let Some((tag, permutations)) = &retail {
                for (n, p) in permutations.iter().enumerate() {
                    let name = p.name.clone().unwrap_or_else(|| format!("Take {}", n + 1));
                    let edited = n == target.permutation && end > 0;
                    let take = if edited { self.draft.measured.get(&None) } else { self.takes.measured.get(&n) };
                    let length = take.map_or(String::new(), |t| format!("{:.2} s", t.length));
                    let loudness = loudness(take);
                    let peaks = peaks(take);
                    let key = format!("sound-game-retail-take-{n}");
                    let (often, history) = plays.show(target.range, n);
                    col.band(TAKE_ROW, |area| {
                        if take_row(ui, area, &key, &name, peaks, &length, &loudness, &often, &history, n == target.permutation) {
                            if edited {
                                mark = Some(0..end);
                            } else {
                                heard = Some((*tag, n));
                            }
                        }
                    });
                }
            } else if end > 0 {
                let length = format!("{:.2} s", end as f64 / f64::from(project.rate));
                let (often, history) = plays.show(target.range, target.permutation);
                let take = self.draft.measured.get(&None);
                let loudness = loudness(take);
                col.band(TAKE_ROW, |area| {
                    if take_row(ui, area, "sound-game-mix-take", "Take 1", peaks(take), &length, &loudness, &often, &history, true) {
                        mark = Some(0..end);
                    }
                });
            } else {
                col.put(|_| words::muted(ui, "Bring in a sound or record a take."));
            }
            if !project.marks.is_empty() && target.looping.is_none() {
                col.put(|_| {
                    let shown = if target.labels.is_empty() { "Use labels as takes" } else { "Use the whole sound" };
                    if Button::new("sound-game-takes-use-labels", shown, "Chooses whether Save writes labelled stretches as separate takes").show(ui) {
                        let labels = if target.labels.is_empty() { project.marks.iter().map(|m| m.id).collect() } else { Vec::new() };
                        let result = cx.app.mix_game_labels(id, labels);
                        report(cx.app, result);
                    }
                });
            }
        });
        if let Some((tag, n)) = heard {
            if let Ok(pcm) = cx.app.sound_clip(tag, target.range, n) {
                self.takes.measured.entry(n).or_insert_with(|| measure(&pcm.pcm, pcm.channels, pcm.rate));
            }
            let result = cx.app.sound_play(tag, target.range, n, 0).map(drop).map_err(|why| why.to_string());
            report(cx.app, result);
        }
        if let Some(span) = mark {
            let tracks = project.tracks.iter().map(|track| track.id).collect();
            if let Ok(mix) = cx.app.mixes.get_mut(id) {
                mix.stretch = Some(sound_edit::project::Selection { from: span.start, to: span.end, tracks });
                mix.head = span.start;
            }
            let result = cx.app.mix_play_part(id, Some(span.start), Some(span.end));
            report(cx.app, result);
        }
    }
}

fn measure(pcm: &[i16], channels: u16, rate: u32) -> RetailTake {
    let levels = audio::meter::measure(pcm, channels, rate);
    let loudness = (levels.lufs > audio::meter::SILENCE_DB).then_some(levels.lufs);
    let width = pcm.len().div_ceil(WAVE_POINTS).max(1);
    let peaks = pcm.chunks(width).map(|chunk| {
        chunk.iter().copied().fold([0_i16; 2], |[lo, hi], x| [lo.min(x), hi.max(x)])
    }).collect();
    RetailTake { length: pcm.len() as f64 / f64::from(channels) / f64::from(rate), loudness, peaks }
}

fn loudness(take: Option<&RetailTake>) -> String {
    take.and_then(|take| take.loudness).map_or_else(String::new, |v| format!("{v:.1} LUFS"))
}

fn peaks(take: Option<&RetailTake>) -> &[[i16; 2]] {
    take.map_or(&[][..], |take| take.peaks.as_slice())
}

fn take_columns(area: Area) -> Vec<Area> {
    area.columns(&[Len::Is(88.0), Len::REST, Len::Is(68.0), Len::Is(92.0), Len::Is(80.0), Len::Is(144.0)], space::icon())
}

fn take_headings(ui: &Ui, area: Area) {
    for (cell, text) in take_columns(area).into_iter().zip(["Take", "", "Length", "Loudness", "How often", "The last 8 times"]) {
        cell.paint(t::WINDOW).pad(Pad::sides(space::icon(), 0.0)).draw(ui, |_| words::muted(ui, text));
    }
}

fn take_row(ui: &Ui, area: Area, key: &str, name: &str, peaks: &[[i16; 2]], length: &str, loudness: &str, often: &str, history: &str, selected: bool) -> bool {
    let mut played = false;
    if selected {
        area.paint(t::SELECTED);
    }
    let cells = take_columns(area);
    cells[0].draw(ui, |cell| {
        played = Button::new(key, name, "Hear this take").tone(Tone::Ghost).icon(Icon::Play).width(cell.width()).show(ui);
    });
    if !peaks.is_empty() && selected {
        waveform::clip(cells[1], peaks, None);
    } else if !peaks.is_empty() {
        cells[1].draw(ui, |cell| waveform::Band::Preview.show(ui, peaks, cell.size()));
    }
    for (cell, text) in cells[2..].iter().zip([length, loudness, often, history]) {
        if !text.is_empty() {
            cell.draw(ui, |_| if selected { words::body(ui, text) } else { words::muted(ui, text) });
        }
    }
    played
}
