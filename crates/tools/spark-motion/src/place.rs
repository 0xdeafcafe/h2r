//! Where he hangs and where his box lies: whole, inside the page, clear of
//! the status bar, and so that his light reaches what it means without
//! crossing the box.

use crate::beam::{self, POOL, Rect};
use crate::{FLOAT, Pose};

/// How far he and his box keep from the page's edges.
pub const CORNER: f32 = 14.0;
/// How wide a box may be beside him in `room`.
pub fn widest(room: Rect, tall: f32) -> f32 {
    room[2] - room[0] - 2.0 * CORNER - GAP - 2.0 * reach(tall)[0]
}

/// Between him and his box.
const GAP: f32 = 12.0;
/// How far up the next place is that is tried.
const UP: f32 = 48.0;
/// What adding up may be off by: a box laid against the edge is not past it.
const HAIR: f32 = 0.01;
/// He reaches this many halves of his height from his middle, however he is
/// turned.
const ROUND: f32 = 1.08;

/// His middle and his box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub at: [f32; 2],
    /// Left, top, right, bottom. None while he says nothing.
    pub words: Option<Rect>,
    /// His light has a free way to what he means.
    pub clear: bool,
    pick: usize,
}

impl Stand {
    /// Him at `at` with nothing to say.
    pub fn alone(at: [f32; 2]) -> Self {
        Self { at, words: None, clear: true, pick: 0 }
    }

    /// Whether he, at `at` on the way to his place, is over his box: it
    /// comes once he is past it. In his place he never is, unless the room
    /// is too small to have them side by side.
    pub fn crosses(&self, at: [f32; 2], tall: f32) -> bool {
        let Some(words) = self.words else { return false };
        if (at[0] - self.at[0]).hypot(at[1] - self.at[1]) <= GAP {
            return false;
        }
        let r = tall * 0.5 * ROUND;
        meet([at[0] - r, at[1] - r, at[0] + r, at[1] + r], words)
    }
}

/// The part of `page` that is in a window of `window` points with a status
/// bar `status` points tall at its foot.
pub fn room(page: Rect, window: [f32; 2], status: f32) -> Rect {
    [page[0].max(0.0), page[1].max(0.0), page[2].min(window[0]), page[3].min(window[1] - status)]
}

/// Half the square that holds him, `tall` points tall, wherever the float
/// has him.
fn reach(tall: f32) -> [f32; 2] {
    FLOAT.map(|f| tall * 0.5 * ROUND + f)
}

/// Where he hangs in `room`, with a box of `words` points while he talks,
/// `on` what he means. `was` keeps him where he is while that still does.
/// None where the room does not hold him.
pub fn stand(room: Rect, tall: f32, words: Option<[f32; 2]>, on: Option<Rect>, was: Option<&Stand>) -> Option<Stand> {
    let [rx, ry] = reach(tall);
    let [l, t, r, b] = [room[0] + CORNER, room[1] + CORNER, room[2] - CORNER, room[3] - CORNER];
    if r - l < 2.0 * rx || b - t < 2.0 * ry {
        return None;
    }
    let corner = [r - rx, b - ry];
    let Some([w, h]) = words else {
        return Some(Stand { at: corner, words: None, clear: true, pick: 0 });
    };
    let row = h.max(2.0 * ry);
    let rows = (((b - t - row) / UP).floor().max(0.0) as usize + 1).min(40);
    // Four a row: him right or left of his box at the right edge, and the
    // same at the left edge.
    let one = |pick: usize| {
        let foot = b - (pick / 4) as f32 * UP;
        let whole = w + GAP + 2.0 * rx;
        let left = if pick % 4 < 2 { r - whole } else { l };
        let (him, his) = if pick.is_multiple_of(2) { (left + w + GAP + rx, left) } else { (left + rx, left + GAP + 2.0 * rx) };
        let at = [him, foot - ry];
        let words = [his, foot - h, his + w, foot];
        let fits = words[0] >= l - HAIR && words[2] <= r + HAIR && words[1] >= t - HAIR;
        let clear = fits && on.is_none_or(|on| {
            let lit = [on[0] - POOL, on[1] - POOL, on[2] + POOL, on[3] + POOL];
            !meet(lit, words) && !meet(lit, [at[0] - rx, at[1] - ry, at[0] + rx, at[1] + ry]) && lights(at, tall, on, words)
        });
        Stand { at, words: Some(words), clear, pick }
    };
    let kept = was.filter(|w| w.words.is_some() && w.pick < rows * 4).map(|w| one(w.pick));
    let mut all = kept.into_iter().chain((0..rows * 4).map(one));
    let found = all.find(|s| s.clear);
    Some(found.unwrap_or_else(|| {
        let mut words = one(0);
        // Too small a room for the box and the light: the box stays in it.
        if let Some(rect) = &mut words.words {
            *rect = [rect[0].max(l), rect[1].max(t), rect[2], rect[3]];
        }
        words
    }))
}

/// The places of [`rest`] are counted from here.
const RESTS: usize = 2000;
/// How much less he must hide to go to another place, in square points: he
/// does not hop about for a little.
const WORTH: f32 = 2400.0;
/// The same for a button in the corner he rests in: a strip of one.
const STRIP: f32 = 100.0;
/// A control wider than this is a row or a field, which is pressed beside him.
const BUTTON: f32 = 200.0;
/// How much more it is to hide a part of such a button than of a row: he
/// means one of a few choices, and the others are read with it.
const CHOICE: f32 = 10.0;

/// Where he rests in `room` while he says nothing: its corner at the foot, or
/// up the same edge where a button of `others` is in that corner. None where
/// the room does not hold him.
pub fn rest(room: Rect, tall: f32, others: &[Rect], was: Option<&Stand>) -> Option<Stand> {
    let corner = stand(room, tall, None, None, None)?;
    let [rx, ry] = reach(tall);
    let rows = ((corner.at[1] - ry - room[1] - CORNER) / UP).floor().max(0.0) as usize + 1;
    let one = |up: usize| {
        let at = [corner.at[0], corner.at[1] - up as f32 * UP];
        let buttons = others.iter().filter(|o| button(o));
        (hides([at[0] - rx, at[1] - ry, at[0] + rx, at[1] + ry], buttons, room), Stand { at, pick: RESTS + up, ..corner })
    };
    let best = (0..rows).map(one).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let kept = was.and_then(|w| w.pick.checked_sub(RESTS)).filter(|up| *up < rows).unwrap_or(0);
    let kept = one(kept);
    Some(if kept.0 <= best.0 + STRIP { kept.1 } else { best.1 })
}

fn button(a: &Rect) -> bool {
    a[2] - a[0] <= BUTTON
}

fn area(a: Rect) -> f32 {
    (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0)
}

/// How much of `others` lies under `a`. What fills the page is not hidden by
/// him: it is a picture.
fn hides<'a>(a: Rect, others: impl Iterator<Item = &'a Rect>, room: Rect) -> f32 {
    others.filter(|o| area(**o) < PICTURE * area(room))
        .map(|o| area([a[0].max(o[0]), a[1].max(o[1]), a[2].min(o[2]), a[3].min(o[3])])).sum()
}

/// Between him and the control he hovers beside.
const BY: f32 = 12.0;
/// How far his box keeps from that control: the line round it is seen.
const CLEAR: f32 = 10.0;
/// The places of [`beside`] are counted from here, those of [`stand`]
/// from 0.
const BESIDES: usize = 1000;
/// What covers this much of the room is a picture, not a control he would
/// hide.
const PICTURE: f32 = 0.2;

/// Where he hovers beside `on`, the control he means, with his box on the
/// far side of him. Of the places that fit he takes the one that hides the
/// least of `others`, a button before a row, and keeps the one he has while
/// that is as good. None where nothing fits, such as beside a picture that fills the page.
pub fn beside(room: Rect, tall: f32, words: Option<[f32; 2]>, on: Rect, others: &[Rect], was: Option<&Stand>) -> Option<Stand> {
    let [rx, ry] = reach(tall);
    let [l, t, r, b] = [room[0] + CORNER, room[1] + CORNER, room[2] - CORNER, room[3] - CORNER];
    if r - l < 2.0 * rx || b - t < 2.0 * ry {
        return None;
    }
    let near = [((on[0] + on[2]) * 0.5).clamp(l + rx, r - rx), ((on[1] + on[3]) * 0.5).clamp(t + ry, b - ry)];
    let keep = [on[0] - CLEAR, on[1] - CLEAR, on[2] + CLEAR, on[3] + CLEAR];
    let within = |a: Rect| a[0] >= l - HAIR && a[1] >= t - HAIR && a[2] <= r + HAIR && a[3] <= b + HAIR;
    let hides = |a: Rect| {
        let others = || others.iter().filter(|o| !holds(**o, on));
        hides(a, others(), room) + CHOICE * hides(a, others().filter(|o| button(o)), room)
    };
    let one = |pick: usize| {
        let at = match pick / 10 {
            0 => [on[0] - BY - rx, near[1]],
            1 => [on[2] + BY + rx, near[1]],
            2 => [near[0], on[1] - BY - ry],
            _ => [near[0], on[3] + BY + ry],
        };
        let him = [at[0] - rx, at[1] - ry, at[0] + rx, at[1] + ry];
        let his = words.map(|[w, h]| {
            // Left and right of him: level with him, its top, or its foot.
            // Under and over him: from his left, or to his right.
            let [x, y] = match pick % 10 {
                n @ 0..6 => [
                    if n < 3 { him[0] - GAP - w } else { him[2] + GAP },
                    [at[1] - h * 0.5, him[1], him[3] - h][n % 3],
                ],
                n => [if n % 2 == 0 { him[0] } else { him[2] - w }, if n < 8 { him[3] + GAP } else { him[1] - GAP - h }],
            };
            [x, y, x + w, y + h]
        });
        let fits = within(him) && !meet(him, on) && his.is_none_or(|his| within(his) && !meet(his, keep));
        fits.then(|| (hides(him) + his.map_or(0.0, hides), Stand { at, words: his, clear: true, pick: BESIDES + pick }))
    };
    let best = (0..40).filter_map(one).min_by(|a, b| a.0.total_cmp(&b.0))?;
    // He does not hop about for a little less hidden.
    let kept = was.and_then(|w| w.pick.checked_sub(BESIDES)).filter(|pick| *pick < 40).and_then(one);
    Some(kept.filter(|k| k.0 <= best.0 + WORTH).unwrap_or(best).1)
}

/// The place of [`visit`], past those of [`rest`].
const VISIT: usize = 3000;

/// Where he hovers when a page has a place for him, `on`: in the middle of it.
/// None where the window does not hold him whole there, so that nothing cuts
/// him and he is never moved off the words beside it.
pub fn visit(window: Rect, tall: f32, on: Rect) -> Option<Stand> {
    let at = [(on[0] + on[2]) * 0.5, (on[1] + on[3]) * 0.5];
    let [rx, ry] = reach(tall);
    let him = [at[0] - rx, at[1] - ry, at[0] + rx, at[1] + ry];
    holds(window, him).then_some(Stand { at, words: None, clear: true, pick: VISIT })
}

/// The places of [`put`] are counted from here, past that of [`visit`].
const PUT: usize = 4000;

/// How far across and down `room` a middle `at` is, 0 to 1: what is kept of
/// where somebody put him, so that he has it in a window of another size.
pub fn part(room: Rect, at: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|n| ((at[n] - room[n]) / (room[n + 2] - room[n]).max(1.0)).clamp(0.0, 1.0))
}

/// Where he is once somebody put him `part` of the way across and down
/// `room`, whole in it, with his box on a side that has room: one his light
/// reaches `on` from, and the one it is on already while that will do. None
/// where the room does not hold him.
pub fn put(room: Rect, tall: f32, part: [f32; 2], words: Option<[f32; 2]>, on: Option<Rect>, was: Option<&Stand>) -> Option<Stand> {
    let half = reach(tall);
    if (0..2).any(|n| room[n + 2] - room[n] < 2.0 * half[n]) {
        return None;
    }
    let at = [0, 1].map(|n| (room[n] + part[n] * (room[n + 2] - room[n])).clamp(room[n] + half[n], room[n + 2] - half[n]));
    let him = [at[0] - half[0], at[1] - half[1], at[0] + half[0], at[1] + half[1]];
    let Some([w, h]) = words else {
        return Some(Stand { at, words: None, clear: true, pick: PUT });
    };
    let inner = [room[0] + CORNER, room[1] + CORNER, room[2] - CORNER, room[3] - CORNER];
    // Inside the room as far as it is wide enough for the box.
    let within = |x: f32, y: f32| {
        let [x, y] = [x.min(inner[2] - w).max(inner[0]), y.min(inner[3] - h).max(inner[1])];
        [x, y, x + w, y + h]
    };
    // Left and right of him, his foot level with its own, and then over and
    // under him.
    let one = |pick: usize| {
        let words = match pick {
            0 => within(him[0] - GAP - w, him[3] - h),
            1 => within(him[2] + GAP, him[3] - h),
            2 => within(at[0] - w * 0.5, him[1] - GAP - h),
            _ => within(at[0] - w * 0.5, him[3] + GAP),
        };
        let clear = !meet(words, him) && on.is_none_or(|on| !meet(on, words) && !meet(on, him) && lights(at, tall, on, words));
        Stand { at, words: Some(words), clear, pick: PUT + pick }
    };
    let kept = was.and_then(|w| w.pick.checked_sub(PUT)).filter(|pick| *pick < 4).map(one);
    let all = || kept.into_iter().chain((0..4).map(one));
    let off_him = |s: &Stand| s.words.is_some_and(|words| !meet(words, him));
    Some(all().find(|s| s.clear).or_else(|| all().find(off_him)).unwrap_or_else(|| one(0)))
}

/// How near his place he is let go of to go into it, and how fast he is
/// thrown at it from anywhere, in points and points a second.
const INTO: f32 = 80.0;
const THROW: f32 = 700.0;
/// How far off the way there a throw may go: the cosine of 32 degrees.
const TOWARDS: f32 = 0.85;

/// Whether somebody who lets go of him `at`, moving at `speed`, sends him
/// back into his place, `home`.
pub fn thrown_home(at: [f32; 2], speed: [f32; 2], home: [f32; 2]) -> bool {
    let way = [home[0] - at[0], home[1] - at[1]];
    let far = way[0].hypot(way[1]);
    let fast = speed[0].hypot(speed[1]);
    far < INTO || fast >= THROW && way[0] * speed[0] + way[1] * speed[1] >= TOWARDS * far * fast
}

fn holds(a: Rect, b: Rect) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
}

/// Whether the light from him at `at` onto `on` keeps off `words`, wherever
/// on him his eye is.
pub fn lights(at: [f32; 2], tall: f32, on: Rect, words: Rect) -> bool {
    let to = [(on[0] + on[2]) * 0.5, (on[1] + on[3]) * 0.5];
    let way = [to[0] - at[0], to[1] - at[1]];
    let long = way[0].hypot(way[1]);
    if long < 1.0 {
        return false;
    }
    let side = [-way[1] / long, way[0] / long];
    let ends = [(at, tall * 0.5), (to, beam::lands(way, on))];
    let [near, far] = ends.map(|(p, half)| [-half, half].map(|o| [p[0] + side[0] * o, p[1] + side[1] * o]));
    let cone = [near[0], near[1], far[1], far[0]];
    let rect = [[words[0], words[1]], [words[2], words[1]], [words[2], words[3]], [words[0], words[3]]];
    // Two shapes without hollows are apart where some side of one parts them.
    let parts = |a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]| (0..4).any(|i| {
        let (p, q) = (a[i], a[(i + 1) % 4]);
        let n = [q[1] - p[1], p[0] - q[0]];
        let ends = |s: &[[f32; 2]; 4]| s.iter().map(|v| v[0] * n[0] + v[1] * n[1]).fold([f32::MAX, f32::MIN], |e, d| [e[0].min(d), e[1].max(d)]);
        let (a, b) = (ends(a), ends(b));
        a[1] < b[0] || b[1] < a[0]
    });
    parts(&cone, &rect) || parts(&rect, &cone)
}

/// Whether a press at `point` is for what lies under `him`, not for him: the
/// middle of the control there is behind him, so there is little of it left
/// to press beside him. A long row or a whole picture has its middle
/// elsewhere, and he is pressed over it.
pub fn gives_way(him: Rect, point: [f32; 2], mut controls: impl Iterator<Item = Rect>) -> bool {
    let over = |[l, t, r, b]: Rect, [x, y]: [f32; 2]| x >= l && x < r && y >= t && y < b;
    controls.any(|c| over(c, point) && over(him, [(c[0] + c[2]) * 0.5, (c[1] + c[3]) * 0.5]))
}

fn meet(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Keep him whole in `room` on his way from place to place.
pub fn hold(pose: &mut Pose, room: Rect, tall: f32) {
    let r = tall * 0.5 * ROUND;
    for axis in 0..2 {
        let [from, to] = [room[axis] + r, room[axis + 2] - r];
        if from < to {
            pose.at[axis] = pose.at[axis].clamp(from, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, FRAME, Mood, Want};

    const STATUS: f32 = 24.0;

    #[test]
    fn thrown_at_the_corner_he_goes_home_and_put_down_he_stays() {
        let home = [1424.0, 888.0];
        assert!(thrown_home([700.0, 400.0], [1500.0, 1000.0], home));
        assert!(!thrown_home([700.0, 400.0], [0.0, 0.0], home), "he was put down");
        assert!(!thrown_home([700.0, 400.0], [150.0, 100.0], home), "he was moved slowly");
        assert!(!thrown_home([700.0, 400.0], [-1500.0, 300.0], home), "he was thrown elsewhere");
        assert!(thrown_home([1380.0, 850.0], [0.0, 0.0], home), "he was put into it");
    }

    const TALL: f32 = 84.0;
    const WORDS: [f32; 2] = [320.0, 128.0];

    /// Windows of every shape, with and without a pane at the right.
    fn rooms() -> impl Iterator<Item = ([f32; 2], Rect)> {
        let sizes = (3..=26).flat_map(|w| (2..=16).map(move |h| [w as f32 * 100.0 + 7.0, h as f32 * 100.0 + 3.0]));
        sizes.flat_map(|window| {
            // A page that says it goes under the bar and past the edge too.
            [[0.0, 90.0, window[0], window[1]], [220.0, 90.0, window[0] - 300.0, window[1] - 50.0], [0.0, 60.0, window[0] + 40.0, window[1] + 40.0]]
                .map(|page| (window, room(page, window, STATUS)))
        })
    }

    fn inside([l, t, r, b]: Rect, window: [f32; 2]) -> bool {
        l >= 0.0 && t >= 0.0 && r <= window[0] && b <= window[1] - STATUS
    }

    #[test]
    fn he_is_whole_and_off_the_status_bar_in_every_window() {
        let mut stood = 0;
        for (window, room) in rooms() {
            for (tall, words) in [(60.0, None), (TALL, Some(WORDS))] {
                let Some(stand) = stand(room, tall, words, None, None) else { continue };
                stood += 1;
                let [x, y] = reach(tall);
                let [cx, cy] = stand.at;
                assert!(inside([cx - x, cy - y, cx + x, cy + y], window) || words.is_some_and(|w| room[2] - room[0] < w[0] + 200.0), "{window:?} {stand:?}");
                // As he flies in, and for a while after.
                let mut body = Body::default();
                let want = Want { at: stand.at, look: None, mood: Mood::Calm, met: false, points: false, still: false, away: false, carried: false };
                body.enter([cx + 300.0, cy + 300.0], want);
                for _ in 0..90 {
                    let mut pose = body.step(want, FRAME);
                    hold(&mut pose, room, tall);
                    let half = tall * 0.5 * ROUND;
                    assert!(inside([pose.at[0] - half, pose.at[1] - half, pose.at[0] + half, pose.at[1] + half], window), "{window:?} {pose:?}");
                }
            }
        }
        assert!(stood > 1000, "{stood}");
    }

    #[test]
    fn his_light_never_crosses_his_box() {
        let (mut all, mut lit) = (0, 0);
        for (window, room) in rooms().filter(|(_, r)| r[2] - r[0] > 560.0 && r[3] - r[1] > 330.0) {
            for i in 0..12 {
                for j in 0..9 {
                    let at = [window[0] * i as f32 / 12.0, (window[1] - 40.0) * j as f32 / 9.0];
                    let on = [at[0], at[1], at[0] + 90.0, at[1] + 24.0];
                    let stand = stand(room, TALL, Some(WORDS), Some(on), None).unwrap();
                    let words = stand.words.unwrap();
                    assert!(inside(words, window), "{window:?} {stand:?}");
                    all += 1;
                    if !stand.clear {
                        continue;
                    }
                    lit += 1;
                    // The light as it is really drawn, not only its outline.
                    let beam = beam::shine(stand.at, on, 1.0, 1.0, true);
                    for [x, y] in beam.shapes.iter().flat_map(|s| s.points) {
                        // Its soft edge may touch, its body may not.
                        let near = 0.6 * beam::lands([on[0] - stand.at[0], on[1] - stand.at[1]], on);
                        let deep = [words[0] + near, words[1] + near, words[2] - near, words[3] - near];
                        assert!(!(x > deep[0] && x < deep[2] && y > deep[1] && y < deep[3]), "{window:?} {on:?} {stand:?}");
                    }
                    assert!(!meet(words, on));
                }
            }
        }
        assert!(lit as f32 > 0.99 * all as f32, "he found a place for {lit} of {all}");
    }

    #[test]
    fn he_visits_a_page_where_the_window_holds_him_whole() {
        let window = [0.0, 0.0, 1440.0, 876.0];
        let on = [1190.0, 200.0, 1294.0, 304.0];
        let there = visit(window, 102.0, on).unwrap();
        assert_eq!((there.at, there.words), ([1242.0, 252.0], None));
        // The panel was made wider: he goes with it.
        assert_eq!(visit(window, 102.0, [1000.0, 200.0, 1104.0, 304.0]).unwrap().at, [1052.0, 252.0]);
        assert_eq!(visit(window, 102.0, [1390.0, 200.0, 1494.0, 304.0]), None, "past the edge");
        assert_eq!(visit(window, 102.0, [1190.0, 800.0, 1294.0, 904.0]), None, "under the status bar");
        // From there he goes back to his corner, whatever his last place was.
        let home = rest(window, 62.0, &[], Some(&there)).unwrap();
        assert_eq!(home.at, rest(window, 62.0, &[], None).unwrap().at);
        assert_eq!(stand(window, TALL, Some(WORDS), None, Some(&there)), stand(window, TALL, Some(WORDS), None, None));
    }

    #[test]
    fn he_stays_put_while_his_place_still_does() {
        let room = [0.0, 90.0, 1440.0, 876.0];
        let on = [300.0, 300.0, 380.0, 324.0];
        let first = stand(room, TALL, Some(WORDS), Some(on), None).unwrap();
        let scrolled = on.map(|v| v + 3.0);
        let next = stand(room, TALL, Some([WORDS[0], 131.0]), Some(scrolled), Some(&first)).unwrap();
        assert_eq!(first.at, next.at);
    }

    #[test]
    fn he_rests_clear_of_a_button_in_the_corner() {
        let room = [240.0, 160.0, 1000.0, 820.0];
        let corner = stand(room, 60.0, None, None, None).unwrap().at;
        assert_eq!(rest(room, 60.0, &[], None).unwrap().at, corner);
        // The bar at the foot of a preview, with its button at the right.
        let button = [900.0, 794.0, 990.0, 814.0];
        let up = rest(room, 60.0, &[button, room], None).unwrap();
        let [x, y] = reach(60.0);
        assert!(!meet([up.at[0] - x, up.at[1] - y, up.at[0] + x, up.at[1] + y], button), "{up:?}");
        assert!(up.at[0] == corner[0] && up.at[1] > corner[1] - 120.0, "no further than he must: {up:?}");
        // The button went: he does not hop back for nothing.
        assert_eq!(rest(room, 60.0, &[], Some(&up)).unwrap().at, up.at);
        // Rows the whole way up: his corner is as good as any.
        let rows: Vec<Rect> = (0..40).map(|n| [240.0, n as f32 * 22.0, 1000.0, n as f32 * 22.0 + 22.0]).collect();
        assert_eq!(rest(room, 60.0, &rows, None).unwrap().at, corner);
    }

    #[test]
    fn he_hovers_right_beside_any_control_and_covers_none_of_it() {
        for (window, _) in rooms().filter(|(w, _)| w[0] > 900.0 && w[1] > 600.0) {
            let room = room([0.0, 0.0, window[0], window[1]], window, STATUS);
            for i in 0..12 {
                for j in 0..9 {
                    let at = [(window[0] - 90.0) * i as f32 / 11.0, (window[1] - STATUS - 24.0) * j as f32 / 8.0];
                    let on = [at[0], at[1], at[0] + 90.0, at[1] + 24.0];
                    let stand = beside(room, TALL, Some(WORDS), on, &[], None).unwrap_or_else(|| panic!("{window:?} {on:?}: no place"));
                    let [x, y] = reach(TALL);
                    let him = [stand.at[0] - x, stand.at[1] - y, stand.at[0] + x, stand.at[1] + y];
                    let his = stand.words.unwrap();
                    assert!(inside(him, window) && inside(his, window), "{window:?} {on:?} {stand:?}");
                    assert!(!meet(him, on) && !meet(his, on) && !meet(him, his), "{window:?} {on:?} {stand:?}");
                    let off = [(on[0] - him[2]).max(him[0] - on[2]), (on[1] - him[3]).max(him[1] - on[3])];
                    assert!(off[0].max(off[1]) < BY + 0.1, "{window:?} {on:?} {stand:?}: he is not beside it");
                }
            }
        }
    }

    #[test]
    fn he_hides_the_least_and_does_not_hop() {
        let room = [0.0, 0.0, 1440.0, 876.0];
        let on = [600.0, 400.0, 690.0, 424.0];
        // A column of rows at its left: he goes to the other side.
        let rows: Vec<Rect> = (0..30).map(|n| [200.0, 20.0 + 24.0 * n as f32, 590.0, 42.0 + 24.0 * n as f32]).collect();
        let first = beside(room, TALL, Some(WORDS), on, &rows, None).unwrap();
        assert!(first.at[0] > on[2], "{first:?}");
        let next = beside(room, TALL, Some([WORDS[0], 131.0]), on.map(|v| v + 2.0), &rows, Some(&first)).unwrap();
        assert_eq!(first.pick, next.pick);
        // A picture that fills the page has no side.
        assert!(beside(room, TALL, Some(WORDS), [40.0, 90.0, 1400.0, 870.0], &[], None).is_none());
    }

    #[test]
    fn he_leaves_the_choices_beside_the_one_he_means_in_sight() {
        let room = [0.0, 0.0, 1440.0, 876.0];
        // One of three choices, with a line of its own between wide rows and
        // a list at the left: there is least under him over the choices.
        let on = [408.0, 164.0, 458.0, 184.0];
        let choices = [[460.0, 164.0, 530.0, 184.0], [532.0, 164.0, 580.0, 184.0]];
        let rows = |[l, r]: [f32; 2], tops: &[f32]| tops.iter().map(|y| [l, *y, r, y + 24.0]).collect::<Vec<Rect>>();
        let mut others = rows([408.0, 1010.0], &[58.0, 82.0, 106.0, 218.0, 242.0, 266.0]);
        others.extend(rows([20.0, 390.0], &[82.0, 106.0, 130.0, 154.0, 178.0, 202.0, 226.0]));
        others.extend(choices);
        let stand = beside(room, 64.0, None, on, &others, None).unwrap();
        let [x, y] = reach(64.0);
        let him = [stand.at[0] - x, stand.at[1] - y, stand.at[0] + x, stand.at[1] + y];
        assert!(choices.iter().all(|c| !meet(him, *c)), "{stand:?}");
    }

    #[test]
    fn a_button_under_him_takes_its_own_press() {
        let him = [900.0, 600.0, 962.0, 662.0];
        let button = [880.0, 620.0, 970.0, 648.0];
        let row = [300.0, 620.0, 970.0, 642.0];
        let picture = [220.0, 90.0, 980.0, 680.0];
        assert!(gives_way(him, [925.0, 634.0], [picture, button].into_iter()));
        // Beside the button, and over what is pressed elsewhere, it is his.
        assert!(!gives_way(him, [925.0, 655.0], [picture, button].into_iter()));
        assert!(!gives_way(him, [925.0, 634.0], [picture, row].into_iter()));
    }

    #[test]
    fn he_stays_where_he_was_put_whole_and_beside_his_box() {
        for (window, _) in rooms().step_by(3).filter(|(w, _)| w[0] > 800.0 && w[1] > 400.0) {
            let room = room([0.0, 0.0, f32::MAX, f32::MAX], window, STATUS);
            for i in 0..=10 {
                for j in 0..=10 {
                    let share = [i as f32 / 10.0, j as f32 / 10.0];
                    let quiet = put(room, 60.0, share, None, None, None).unwrap();
                    let talks = put(room, TALL, share, Some(WORDS), None, None).unwrap();
                    let [rx, ry] = reach(TALL);
                    let him = [talks.at[0] - rx, talks.at[1] - ry, talks.at[0] + rx, talks.at[1] + ry];
                    assert!(inside(him, window) && inside(talks.words.unwrap(), window), "{window:?} {talks:?}");
                    assert!(!meet(him, talks.words.unwrap()), "{window:?} {talks:?}");
                    // Kept as it is written down, he is there again.
                    let again = put(room, 60.0, part(room, quiet.at), None, None, None).unwrap();
                    assert!((again.at[0] - quiet.at[0]).hypot(again.at[1] - quiet.at[1]) < 0.01, "{again:?} {quiet:?}");
                    // His box does not go to his other side as he is moved a little.
                    let next = put(room, TALL, [share[0] * 0.999, share[1]], Some(WORDS), None, Some(&talks)).unwrap();
                    assert_eq!(next.pick, talks.pick);
                }
            }
        }
        assert!(put([0.0, 0.0, 40.0, 40.0], 60.0, [0.5; 2], None, None, None).is_none());
    }

    #[test]
    fn his_box_waits_while_he_flies_over_it() {
        // Settings' How often: he comes from the corner, and his box lies
        // between.
        let on = [408.0, 189.0, 457.0, 207.0];
        let stand = beside([0.0, 0.0, 1440.0, 876.0], TALL, Some([320.0, 62.0]), on, &[], None).unwrap();
        let [l, t, r, b] = stand.words.unwrap();
        assert!(stand.crosses([(l + r) * 0.5, (t + b) * 0.5], TALL));
        assert!(!stand.crosses(stand.at, TALL));
        assert!(!stand.crosses([stand.at[0] + FLOAT[0], stand.at[1] - FLOAT[1]], TALL), "the float hides it");
        assert!(!stand.crosses([1300.0, 800.0], TALL), "he is far off yet");
        assert!(!Stand { words: None, ..stand }.crosses([l, t], TALL));
    }

    #[test]
    fn a_light_through_the_box_is_seen() {
        // The capture that was wrong: his box between him and Home's rows.
        let words = [1066.0, 576.0, 1248.0, 776.0];
        assert!(!lights([1400.0, 870.0], 64.0, [860.0, 380.0, 900.0, 400.0], words));
        assert!(lights([1400.0, 870.0], 64.0, [1390.0, 100.0, 1410.0, 120.0], words));
    }
}
