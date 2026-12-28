//! Sound on a timeline: bars that show their waveform, and a stretch of
//! time picked by a drag across it. A [`Span::sweeping`] turns it on. A bar
//! is then moved by the strip with its name, and a press under that puts
//! the playhead there or begins a stretch.
use super::*;

/// The strip of a bar that has its name, over its waveform.
const STRIP: f32 = 14.0;
/// How far the arrows go, s.
const NUDGE: f32 = 0.01;

/// A stretch of time picked on some of the tracks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stretch {
    pub from: f32,
    pub to: f32,
    /// In the order of the timeline.
    pub tracks: Vec<u32>,
}

/// A bar's waveform, as far as it is in sight.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wave<'a> {
    /// The times of the first column's start and the last one's end.
    pub over: [f32; 2],
    /// The lowest and the highest of each column, -1 to 1.
    pub columns: &'a [[f32; 2]],
    /// A picture of it to show in place of the columns, over the same time.
    pub picture: Option<TextureId>,
}

impl Wave<'_> {
    /// How tall the sound of a bar is drawn, on a track `high` points tall.
    pub(crate) fn body(high: f32) -> f32 {
        (high - 2.0 * CLIP_EDGE - STRIP).max(1.0)
    }
}

/// A stretch in hand.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sweep {
    /// The end that stays.
    from: f32,
    /// The rows it began with, the first and the last.
    rows: [usize; 2],
    was: Option<Stretch>,
    /// The bar the press was on, for a press that goes nowhere.
    clip: Option<u32>,
    moved: bool,
}

impl Span {
    /// Use the recording layout's names rail when its compact or tall view changes.
    pub(crate) fn take_names(&mut self, names: f32) {
        if names != self.names_home {
            self.names = names;
            self.names_home = names;
        }
    }

    /// For sound: a drag over a waveform or an empty lane picks a stretch.
    pub(crate) fn sweeping() -> Self {
        Self { sweeps: true, names: SOUND_NAMES, names_home: SOUND_NAMES, ..Self::default() }
    }

    /// A sound editor with the tall ruler and a draggable names rail.
    pub(crate) fn sweeping_ruler() -> Self {
        Self { sweeps: true, ..Self::editor_ruler(SOUND_NAMES) }
    }

    /// The multi-track Sound editor has a wider rail for its controls.
    pub(crate) fn sound_editor() -> Self {
        Self { sweeps: true, ..Self::editor_ruler(audio::RAIL) }
    }

    /// The times at both edges of the lane of a timeline `wide` points wide
    /// that shows `length`, and how wide the lane is: what a waveform needs
    /// columns for.
    pub(crate) fn lane(&self, wide: f32, length: f32) -> ([f32; 2], f32) {
        let room = wide - self.names.min(wide * 0.6);
        let across = Across::new(self, 0.0, room, length);
        ([across.at(0.0), across.at(room)], room)
    }

    /// How many tracks down the bars in hand are from where they began.
    pub(crate) fn rows(&self) -> i32 {
        self.rows
    }

    /// Keep the playhead in sight as it moves.
    pub(crate) fn follow(&mut self) {
        if self.wide > 0.0 && self.hand == Hand::None && !(self.from..self.from + self.wide).contains(&self.head) {
            self.from = self.head;
        }
    }

    /// Look at the stretch. Whether there is one.
    pub(crate) fn near(&mut self) -> bool {
        let Some(s) = &self.stretch else { return false };
        let edge = (s.to - s.from) * 0.2;
        self.look(Some([s.from - edge, s.to + edge]));
        true
    }

    /// Something is dragged.
    pub(crate) fn held(&self) -> bool {
        self.hand != Hand::None
    }

    /// The tracks that are picked by their names.
    pub(crate) fn tracks(&self) -> Vec<u32> {
        self.picked.iter().filter_map(|i| if let Item::Track(t) = i { Some(*t) } else { None }).collect()
    }
}

impl Sweep {
    /// Escape: the stretch that was there before.
    pub(super) fn put_back(self, span: &mut Span) {
        span.stretch = self.was;
    }
}

/// Whether a press at `y` is under the name's strip of a waveform.
pub(super) fn is_body(c: &Clip<'_>, top: f32, y: f32) -> bool {
    c.wave.is_some() && y > top + STRIP
}

/// The part of a track that a curve over its waveforms stays out of.
pub(super) fn over(track: &Track<'_>) -> f32 {
    if !track.lines.is_empty() && track.clips.iter().any(|c| c.wave.is_some()) { STRIP } else { 0.0 }
}

/// The row `y` is in, or the nearest one.
pub(super) fn row_at(rows: &[Row], y: f32) -> usize {
    rows.iter().position(|r| y < r.top + r.high).unwrap_or(rows.len().saturating_sub(1))
}

/// Which row the bar in hand is of, and the first and the last row of all
/// the bars that move with it.
pub(super) fn rows_of(tracks: &[Track<'_>], clips: &[(u32, f32, f32)], first: usize) -> [usize; 3] {
    let row = |id: u32| tracks.iter().position(|t| t.clips.iter().any(|c| c.id == id)).unwrap_or(0);
    let all = || clips.iter().map(|c| row(c.0));
    [clips.get(first).map_or(0, |c| row(c.0)), all().min().unwrap_or(0), all().max().unwrap_or(0)]
}

/// How many rows down bars of `rows` ([`rows_of`]) go, dragged to row `to`
/// of `count`: as far as all of them still have a track.
pub(super) fn down_to(rows: [usize; 3], to: usize, count: usize) -> i32 {
    let [own, least, most] = rows.map(|r| r as i32);
    (to as i32 - own).clamp(-least, (count as i32 - 1 - most).max(-least))
}

impl Timeline<'_> {
    /// A press on a waveform or an empty lane. Near an end of the stretch,
    /// or with `shift`, it takes the nearer one.
    pub(super) fn sweep(&self, span: &Span, at: f32, row: usize, clip: Option<u32>, across: &Across, shift: bool) -> Hand {
        let Some(track) = self.tracks.get(row) else { return Hand::None };
        let was = span.stretch.clone();
        let near = |e: f32| (e - at).abs() * across.per <= END;
        let held = was.as_ref().filter(|s| shift || s.tracks.contains(&track.id) && (near(s.from) || near(s.to)));
        let (from, rows) = match held {
            Some(s) => {
                let of = |id: Option<&u32>| self.tracks.iter().position(|t| Some(&t.id) == id).unwrap_or(row);
                let other = if (at - s.from).abs() < (at - s.to).abs() { s.to } else { s.from };
                (other, [of(s.tracks.first()), of(s.tracks.last())])
            }
            // From the playhead to here.
            None if shift => (span.head, [row, row]),
            None => (self.catch(at, across.per, span.head, &BTreeSet::new()).min(self.length), [row, row]),
        };
        Hand::Sweep(Sweep { from, rows, was, clip, moved: shift })
    }

    /// The stretch from one time to another on the tracks of `rows`; none
    /// when it has no length.
    fn stretch(&self, a: f32, b: f32, rows: [usize; 2]) -> Option<Stretch> {
        let tracks = self.tracks.get(rows[0]..=rows[1])?.iter().map(|t| t.id).collect();
        (a != b).then(|| Stretch { from: a.min(b), to: a.max(b), tracks })
    }

    /// The stretch in hand follows the pointer, at time `at` over `row`. A
    /// press that went nowhere puts the playhead there and picks the bar
    /// under it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sweeps(&self, s: &mut Sweep, at: f32, row: usize, past: bool, down: bool, across: &Across, span: &mut Span, hits: &mut Vec<Hit>) {
        s.moved |= past;
        if s.moved {
            let to = self.catch(at, across.per, span.head, &BTreeSet::new()).min(self.length);
            let next = self.stretch(s.from, to, [s.rows[0].min(row), s.rows[1].max(row)]);
            if next != span.stretch {
                span.stretch = next;
                span.picked.retain(|i| matches!(i, Item::Track(_)));
                hits.push(Hit::Picked);
            }
        } else if !down {
            span.stretch = None;
            span.picked.clear();
            if let Some(c) = s.clip {
                span.pick(Item::Clip(c));
            }
            hits.push(Hit::Picked);
            span.head = self.held(at).min(self.length);
            hits.push(Hit::Head { at: span.head, done: true });
        }
    }

    /// The arrows, for sound: with Shift the end of the stretch, else the
    /// playhead when no bar and no key is picked. Whether they are taken.
    pub(super) fn nudge(&self, span: &mut Span, side: f32, shift: bool, hits: &mut Vec<Hit>) -> bool {
        let to = |at: f32| self.held(at + side * NUDGE).min(self.length);
        if shift {
            let (from, end, tracks) = match span.stretch.take() {
                Some(s) => (s.from, s.to, s.tracks),
                None => (span.head, span.head, self.lanes(span)),
            };
            let end = to(end).max(from);
            span.stretch = (end > from && !tracks.is_empty()).then_some(Stretch { from, to: end, tracks });
            hits.push(Hit::Picked);
            return true;
        }
        if span.stretch.is_none() && !(span.clips().is_empty() && span.keys().is_empty()) {
            return false;
        }
        span.head = to(span.head);
        hits.push(Hit::Head { at: span.head, done: true });
        true
    }

    /// How far an arrow moves a bar.
    pub(super) fn nudged(&self) -> f32 {
        self.held(NUDGE).max(self.step)
    }

    /// The tracks a stretch made with the keys is on: the ones picked by
    /// name, else all.
    fn lanes(&self, span: &Span) -> Vec<u32> {
        let picked = span.tracks();
        self.tracks.iter().map(|t| t.id).filter(|t| picked.is_empty() || picked.contains(t)).collect()
    }

    /// A bar's strip and its waveform under it.
    pub(super) fn paint_wave(&self, ui: &Ui, dl: &Paint, wave: &Wave<'_>, a: [f32; 2], b: [f32; 2], colour: [f32; 4], across: &Across, faint: f32) {
        let top = (a[1] + STRIP).min(b[1]);
        fill(dl, [a[0], top], b, theme::faded(motion::blend(colour, t::DOCUMENT, 0.62), faint));
        let [from, to] = wave.over.map(|at| across.x(at));
        let mut bottom = b[1];
        if let Some(picture) = wave.picture {
            let spectrum = if wave.columns.is_empty() { top } else { (top + bottom) * 0.5 };
            let tint = theme::faded(theme::IMAGE, faint);
            ui.get_window_draw_list().add_image(picture, [from, spectrum], [to, bottom], [0.0; 2], [1.0; 2], tint);
            if wave.columns.is_empty() {
                return;
            }
            bottom = spectrum;
        }
        let (mid, half) = ((top + bottom) * 0.5, ((bottom - top) * 0.5 - 1.0).max(0.0));
        let each = (to - from) / wave.columns.len().max(1) as f32;
        let left = ui.window_pos()[0].max(a[0]);
        let right = (ui.window_pos()[0] + ui.window_size()[0]).min(b[0]);
        let ink = theme::faded(motion::blend(colour, t::ON_SELECTED, 0.55), faint);
        fill(dl, [a[0].max(left), mid], [right, mid + 1.0], theme::faded(ink, 0.5));
        for (n, [low, high]) in wave.columns.iter().enumerate() {
            let x = from + n as f32 * each;
            let (x, end) = (x.max(left), (x + each.max(1.0)).min(right));
            let [low, high] = [low, high].map(|v| v.clamp(-1.0, 1.0) * half);
            fill(dl, [x, mid - high], [end, mid - low + 1.0], ink);
        }
    }

    /// The stretch, over the tracks it is on.
    pub(super) fn paint_stretch(&self, dl: &Paint, rows: &[Row], across: &Across, span: &Span) {
        let Some(s) = &span.stretch else { return };
        let [a, b] = [s.from, s.to].map(|at| across.x(at).round());
        for row in rows.iter().filter(|r| s.tracks.contains(&self.tracks[r.track].id)) {
            let foot = row.top + row.high;
            fill(dl, [a, row.top], [b, foot], theme::faded(t::ACCENT, 0.3));
            for x in [a, b - 1.0] {
                fill(dl, [x, row.top], [x + 1.0, foot], t::LINK);
            }
        }
    }
}

/// How tall the name's strip of a bar is, for its name.
pub(super) fn strip(c: &Clip<'_>, high: f32) -> f32 {
    if c.wave.is_some() { STRIP.min(high) } else { high }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: u32, from: f32, to: f32) -> Clip<'static> {
        let wave = Some(Wave { over: [from, to], columns: &[[-0.5, 0.5]], picture: None });
        Clip { id, from, to, moves: true, trims: [true; 2], wave, ..Clip::default() }
    }

    fn tracks() -> Vec<Track<'static>> {
        let track = |id, clips| Track { id, high: 60.0, clips, ..Track::default() };
        vec![track(1, vec![clip(11, 0.0, 1.0)]), track(2, vec![clip(12, 0.5, 2.0)]), track(3, Vec::new())]
    }

    fn line<'a>(tracks: &'a [Track<'a>]) -> Timeline<'a> {
        Timeline { id: "test", length: 4.0, clock: Clock::Seconds, step: 0.0, tracks, marks: &[], range: None, snap: true, takes: None, off: None }
    }

    const ACROSS: Across = Across { x: 0.0, from: 0.0, per: 100.0 };

    fn follow(t: &Timeline<'_>, span: &mut Span, hand: Hand, at: f32, row: usize, past: bool) -> Vec<Hit> {
        let Hand::Sweep(mut s) = hand else { panic!("{hand:?}") };
        let mut hits = Vec::new();
        t.sweeps(&mut s, at, row, past, false, &ACROSS, span, &mut hits);
        hits
    }

    #[test]
    fn a_drag_picks_a_stretch_on_every_track_it_passes() {
        let tracks = tracks();
        let t = line(&tracks);
        let mut span = Span::sweeping();
        span.pick(Item::Clip(11));
        let hand = t.sweep(&span, 1.7, 1, Some(12), &ACROSS, false);
        assert_eq!(follow(&t, &mut span, hand, 0.52, 2, true), [Hit::Picked]);
        // It caught on the start of the second bar.
        assert_eq!(span.stretch, Some(Stretch { from: 0.5, to: 1.7, tracks: vec![2, 3] }));
        assert!(span.picked.is_empty());
        // Its nearer end is taken, on the tracks it had and the one there.
        let hand = t.sweep(&span, 1.3, 0, None, &ACROSS, true);
        follow(&t, &mut span, hand, 1.4, 0, false);
        assert_eq!(span.stretch, Some(Stretch { from: 0.5, to: 1.4, tracks: vec![1, 2, 3] }));
        // Escape has the one before.
        let Hand::Sweep(s) = t.sweep(&span, 3.0, 0, None, &ACROSS, false) else { panic!() };
        span.stretch = None;
        s.put_back(&mut span);
        assert!(span.stretch.is_some());
    }

    #[test]
    fn a_press_that_goes_nowhere_puts_the_playhead_there() {
        let tracks = tracks();
        let t = line(&tracks);
        let mut span = Span::sweeping();
        span.stretch = Some(Stretch { from: 0.2, to: 0.4, tracks: vec![1] });
        let hand = t.sweep(&span, 0.8, 1, Some(12), &ACROSS, false);
        assert_eq!(follow(&t, &mut span, hand, 0.8, 1, false), [Hit::Picked, Hit::Head { at: 0.8, done: true }]);
        assert_eq!((span.stretch.clone(), span.clips()), (None, BTreeSet::from([12])));
        // With Shift it is the stretch from the playhead to there.
        let hand = t.sweep(&span, 3.0, 0, None, &ACROSS, true);
        follow(&t, &mut span, hand, 3.0, 0, false);
        assert_eq!(span.stretch, Some(Stretch { from: 0.8, to: 3.0, tracks: vec![1] }));
    }

    #[test]
    fn the_arrows_move_the_playhead_and_with_shift_the_stretchs_end() {
        let tracks = tracks();
        let t = line(&tracks);
        let mut span = Span::sweeping();
        let mut hits = Vec::new();
        assert!(t.nudge(&mut span, 1.0, false, &mut hits));
        assert!((span.head - 0.01).abs() < 1e-6);
        span.pick(Item::Track(2));
        assert!(t.nudge(&mut span, 1.0, true, &mut hits));
        let s = span.stretch.clone().unwrap();
        assert!((s.to - 0.02).abs() < 1e-6 && s.tracks == [2], "{s:?}");
        assert!(t.nudge(&mut span, -1.0, true, &mut hits));
        assert_eq!(span.stretch, None);
        span.pick(Item::Clip(11));
        assert!(!t.nudge(&mut span, 1.0, false, &mut hits), "the bar moves");
    }

    #[test]
    fn a_curve_over_a_waveform_is_taken_where_it_is_drawn() {
        let mut tracks = tracks();
        assert_eq!(over(&tracks[0]), 0.0);
        tracks[0].lines = vec![vec![[0.0, 1.0], [1.0, 0.0]]];
        let row = Row { track: 0, top: 100.0, high: 60.0, strip: over(&tracks[0]) };
        assert_eq!([height_of(1.0, &row), height_of(0.0, &row)], [118.0, 156.0], "under the names, inside the row");
        assert!((row.up(height_of(0.25, &row)) - 0.25).abs() < 1e-5);
        let on = |x, y| on_line(&tracks[0], &row, &ACROSS, [x, y]);
        assert!((on(50.0, 137.0).unwrap() - 0.5).abs() < 1e-5);
        assert_eq!([on(50.0, 150.0), on(150.0, 137.0)], [None; 2], "off it, and past its end");
    }

    #[test]
    fn a_key_that_was_asked_for_is_in_hand_once_it_is_there() {
        let mut tracks = tracks();
        tracks[0].lines = vec![vec![[0.0, 0.5], [1.0, 0.5]]];
        let mut span = Span::sweeping();
        span.stretch = Some(Stretch { from: 0.2, to: 0.4, tracks: vec![1] });
        let mut hits = Vec::new();
        let row = Row { track: 0, top: 0.0, high: 60.0, strip: STRIP };
        line(&tracks).add_key(&row, 0.5, Some(0.5), 30.0, &mut span, &mut hits);
        assert_eq!(hits, [Hit::AddKey { track: 1, at: 0.5, value: Some(0.5) }]);
        assert!(span.held());
        tracks[0].keys = vec![Key { id: 9, at: 0.5, value: Some(0.5) }];
        span.pick(Item::Key(9));
        assert_eq!(span.stretch, None, "a stretch and a key are not picked at once");
        assert!(!line(&tracks).nudge(&mut span, 1.0, false, &mut hits), "the arrows move the key");
    }

    #[test]
    fn bars_go_to_another_track_as_far_as_all_of_them_fit() {
        let tracks = tracks();
        let rows = rows_of(&tracks, &[(11, 0.0, 1.0), (12, 0.5, 2.0)], 1);
        assert_eq!(rows, [1, 0, 1]);
        assert_eq!([0, 1, 2].map(|to| down_to(rows, to, 3)), [0, 0, 1]);
        assert_eq!([0, 1, 2].map(|to| down_to([1, 1, 1], to, 3)), [-1, 0, 1]);
    }

    #[test]
    fn a_bar_with_a_waveform_moves_by_its_name() {
        let row = Row { track: 0, top: 0.0, high: 60.0, strip: 0.0 };
        let c = clip(1, 1.0, 2.0);
        let (a, b) = clip_at(&c, &row, &ACROSS);
        let on = |x: f32, y: f32| part_of(&c, a, b, [x, y], &ACROSS);
        assert_eq!([on(150.0, 8.0), on(150.0, 40.0), on(101.0, 40.0)], [Part::Middle, Part::Body, Part::End(0)]);
    }

    #[test]
    fn a_waveform_is_asked_for_what_is_in_sight() {
        let mut span = Span::sweeping();
        span.look(Some([1.0, 2.0]));
        let ([a, b], wide) = span.lane(960.0, 9.0);
        assert!((a, wide) == (1.0, 800.0) && (b - 2.0).abs() < 1e-5);
        span.head = 5.0;
        span.follow();
        assert_eq!(span.sight(), Some([5.0, 6.0]));
    }
}
