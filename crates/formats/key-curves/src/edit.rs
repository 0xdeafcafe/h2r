//! What a curve editor does to a curve. Every edit leaves a curve: in time
//! order, one key at a time, at least one key.

use crate::{Beyond, Curve, Ease, Handle, Key, Problem, Value, bezier::cubic};

/// One of a key's two handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Before,
    After,
}

impl<V: Value> Curve<V> {
    /// Sets the value at a time: the key there changes, or a new one goes
    /// in with the ease of the stretch it lands in. The curve moves to pass
    /// through it. Returns the key.
    pub fn set(&mut self, at: f64, value: V) -> Result<usize, Problem> {
        let mut key = Key::new(at, value);
        key.check()?;
        let i = self.keys.partition_point(|k| k.at < at);
        if let Some(there) = self.keys.get_mut(i).filter(|k| k.at == at) {
            there.value = value;
        } else {
            key.ease = self.keys[i.saturating_sub(1)].ease;
            self.keys.insert(i, key);
        }
        Ok(i)
    }

    /// Puts a key on the curve without changing its shape, and returns it.
    /// An eased or smooth stretch becomes two free ones to keep it. Outside
    /// the keys it works where the curve holds or carries on, and returns
    /// nothing where it repeats, since a longer curve would repeat later.
    pub fn insert(&mut self, at: f64) -> Option<usize> {
        if !at.is_finite() {
            return None;
        }
        if let Some(i) = self.key_at(at) {
            return Some(i);
        }
        let (first, last) = self.span();
        let end = self.keys.len() - 1;
        let value = self.at(at);
        if at < first || at > last {
            let beyond = if at < first { self.before } else { self.after };
            if !matches!(beyond, Beyond::Hold | Beyond::CarryOn) || !value.is_finite() {
                return None;
            }
            if at < first {
                self.hold_shape(0);
                self.keys.insert(0, Key::new(at, value));
                return Some(0);
            }
            if end > 0 {
                self.hold_shape(end - 1);
            }
            // The last key's ease had nothing to shape until now.
            self.keys[end].ease = Ease::Linear;
            self.keys[end].after = None;
            self.keys.push(Key::new(at, value));
            return Some(end + 1);
        }

        let i = self.index(at);
        let ease = self.keys[i].ease;
        if ease != Ease::Step {
            // A smooth stretch looks at the keys either side of it.
            if i > 0 {
                self.hold_shape(i - 1);
            }
            if i + 1 < end {
                self.hold_shape(i + 1);
            }
        }
        if matches!(ease, Ease::Step | Ease::Linear) {
            self.keys.insert(i + 1, Key::eased(at, value, ease));
            return Some(i + 1);
        }

        // De Casteljau's split, on the time and on each part.
        self.free(i);
        let run = self.run(i);
        let (x1, x2) = self.handle_times(i);
        let s = self.along(i, (at - self.keys[i].at) / run);
        let cut = |c: [f64; 3]| {
            let mix = |a: f64, b: f64| a + (b - a) * s;
            let (a, b, d) = (mix(0.0, c[0]), mix(c[0], c[1]), mix(c[1], c[2]));
            let (ab, bd) = (mix(a, b), mix(b, d));
            let m = cubic(c, s);
            // Each handle from its own key.
            [a, ab - m, bd - m, d - c[2]]
        };
        let times = cut([x1, x2, 1.0]);
        let handle = |n: usize| {
            let at = times[n] * run;
            // Rounding mustn't put a handle on the wrong side of its key.
            let at = if n % 2 == 0 { at.max(0.0) } else { at.min(0.0) };
            Some(Handle {
                at,
                value: V::from_parts(|p| cut(self.controls(i, p))[n]),
            })
        };
        let [leave, before, after, arrive] = [handle(0), handle(1), handle(2), handle(3)];
        self.keys[i].after = leave;
        self.keys[i + 1].before = arrive;
        self.keys.insert(
            i + 1,
            Key {
                before,
                after,
                ..Key::eased(at, value, Ease::Free)
            },
        );
        Some(i + 1)
    }

    /// Takes a key out. The last one left stays, and this says no.
    pub fn remove(&mut self, i: usize) -> bool {
        if self.keys.len() < 2 || i >= self.keys.len() {
            return false;
        }
        self.keys.remove(i);
        true
    }

    /// Sets a key's value, and leaves its time and handles as they are.
    pub fn set_value(&mut self, i: usize, value: V) -> Result<(), Problem> {
        let mut key = self.keys[i];
        key.value = value;
        key.check()?;
        self.keys[i] = key;
        Ok(())
    }

    /// Moves keys in time by `by`, as far as the keys that stay put allow:
    /// a moved key stops `gap` short of one. `gap` is the least time between
    /// two keys, one tick on a timeline of ticks. Returns how far they went.
    pub fn shift(&mut self, picked: &[usize], by: f64, gap: f64) -> f64 {
        if by == 0.0 || !by.is_finite() {
            return 0.0;
        }
        let moves = self.marked(picked);
        let mut room = by.abs();
        for i in 1..self.keys.len() {
            // The key in front, in the way they are going, stays put.
            let blocked = if by > 0.0 {
                moves[i - 1] && !moves[i]
            } else {
                moves[i] && !moves[i - 1]
            };
            if blocked {
                room = room.min((self.run(i - 1) - gap.max(0.0)).max(0.0));
            }
        }
        let by = room.copysign(by);
        if room > 0.0 && self.retime(&moves, |at| at + by) {
            by
        } else {
            0.0
        }
    }

    /// Spreads keys about the time `about`: twice as far from it for `by`
    /// 2. Their handles stretch with them. Says no, and changes nothing,
    /// when they would meet or pass a key that stays put.
    pub fn stretch(&mut self, picked: &[usize], about: f64, by: f64) -> bool {
        if by.is_nan() || by <= 0.0 {
            return false;
        }
        let moves = self.marked(picked);
        if !self.retime(&moves, |at| about + (at - about) * by) {
            return false;
        }
        for (key, _) in self
            .keys
            .iter_mut()
            .zip(&moves)
            .filter(|(_, moves)| **moves)
        {
            for handle in [&mut key.before, &mut key.after].into_iter().flatten() {
                handle.at *= by;
            }
        }
        true
    }

    /// Runs the keys backwards within the time they take. A stepped stretch
    /// holds the value it now starts from.
    pub fn reverse(&mut self) {
        let (first, last) = self.span();
        let old = std::mem::take(&mut self.keys);
        let count = old.len();
        self.keys = (0..count)
            .map(|j| {
                let key = old[count - 1 - j];
                // The stretch after this key is the one that was before it.
                let ease = if j + 1 < count {
                    old[count - 2 - j].ease
                } else {
                    key_last(&old)
                };
                let turn = |h: Handle<V>| Handle {
                    at: -h.at,
                    value: h.value,
                };
                Key {
                    at: match j {
                        0 => first,
                        _ if j + 1 == count => last,
                        _ => first + (last - key.at),
                    },
                    ease: ease.reversed(),
                    before: key.after.map(turn),
                    after: key.before.map(turn),
                    ..key
                }
            })
            .collect();
        std::mem::swap(&mut self.before, &mut self.after);
    }

    /// Copies keys, with their times from the earliest of them.
    pub fn copy(&self, picked: &[usize]) -> Vec<Key<V>> {
        let marked = self.marked(picked);
        let mut keys: Vec<_> = self
            .keys
            .iter()
            .zip(marked)
            .filter(|(_, m)| *m)
            .map(|(k, _)| *k)
            .collect();
        if let Some(start) = keys.first().map(|k| k.at) {
            keys.iter_mut().for_each(|k| k.at -= start);
        }
        keys
    }

    /// Puts copied keys in from `at` on. One that lands on a key replaces
    /// it, and the keys in between stay. Returns the pasted keys.
    pub fn paste(&mut self, keys: &[Key<V>], at: f64) -> Result<Vec<usize>, Problem> {
        let new: Vec<_> = keys
            .iter()
            .map(|k| Key {
                at: k.at + at,
                ..*k
            })
            .collect();
        new.iter().try_for_each(Key::check)?;
        for key in &new {
            let i = self.keys.partition_point(|k| k.at < key.at);
            if let Some(there) = self.keys.get_mut(i).filter(|k| k.at == key.at) {
                *there = *key;
            } else {
                self.keys.insert(i, *key);
            }
        }
        Ok(new.iter().filter_map(|k| self.key_at(k.at)).collect())
    }

    /// Changes how a key gets to the next. Going to [`Ease::Free`] keeps
    /// the shape and gives the stretch handles to pull; going from it drops
    /// them.
    pub fn set_ease(&mut self, i: usize, ease: Ease) {
        if ease == Ease::Free {
            if i + 1 < self.keys.len() {
                self.free(i);
            } else {
                self.keys[i].ease = ease;
            }
            return;
        }
        if self.keys[i].ease == Ease::Free {
            self.keys[i].after = None;
            if let Some(next) = self.keys.get_mut(i + 1) {
                next.before = None;
            }
            for key in self.keys.iter_mut().skip(i).take(2) {
                key.split &= key.before.is_some() || key.after.is_some();
            }
        }
        self.keys[i].ease = ease;
    }

    /// Pulls a handle to `to`, measured from the key. The stretch it shapes
    /// becomes free. Unless the key is split, its other handle turns to
    /// stay in line and keeps its time, if the stretch there bends (smooth
    /// or free). Says no for a handle with no stretch to shape, or one that
    /// isn't finite. A time on the wrong side of the key counts as nought.
    pub fn set_handle(&mut self, i: usize, side: Side, to: Handle<V>) -> bool {
        let count = self.keys.len();
        // The stretches before and after the key, by the key they start at.
        let back = i.checked_sub(1).filter(|_| i < count);
        let ahead = (i + 1 < count).then_some(i);
        let (own, other) = match side {
            Side::Before => (back, ahead),
            Side::After => (ahead, back),
        };
        let Some(own) = own else { return false };
        if !to.at.is_finite() || !to.value.is_finite() {
            return false;
        }
        let split = self.keys[i].split;
        self.free(own);
        let turns =
            other.filter(|&o| !split && matches!(self.keys[o].ease, Ease::Smooth | Ease::Free));
        if let Some(o) = turns {
            self.free(o);
        }
        let to = Handle {
            at: match side {
                Side::Before => to.at.min(0.0),
                Side::After => to.at.max(0.0),
            },
            ..to
        };
        let key = &mut self.keys[i];
        key.split = split;
        let (pulled, opposite) = match side {
            Side::Before => (&mut key.before, &mut key.after),
            Side::After => (&mut key.after, &mut key.before),
        };
        *pulled = Some(to);
        if turns.is_some()
            && let Some(opposite) = opposite
        {
            in_line(&to, opposite);
        }
        true
    }

    /// Lets a key's handles turn by themselves, or joins them again, which
    /// turns `before` into line with `after`.
    pub fn set_split(&mut self, i: usize, split: bool) {
        let key = &mut self.keys[i];
        key.split = split;
        if !split && let (Some(after), Some(before)) = (key.after, &mut key.before) {
            in_line(&after, before);
        }
    }

    /// Makes the stretch after key `i` free, with handles that give the
    /// shape it already has. A step becomes an ease in and out.
    fn free(&mut self, i: usize) {
        let run = self.run(i);
        let (x1, x2) = self.handle_times(i);
        let after = Handle {
            at: x1 * run,
            value: V::from_parts(|p| self.controls(i, p)[0]),
        };
        let before = Handle {
            at: ((x2 - 1.0) * run).min(0.0),
            value: V::from_parts(|p| {
                let c = self.controls(i, p);
                c[1] - c[2]
            }),
        };
        self.keys[i].after = Some(after);
        self.keys[i].ease = Ease::Free;
        self.keys[i + 1].before = Some(before);
        for k in [i, i + 1] {
            let shaped = k > 0 && self.keys[k - 1].ease == Ease::Free;
            let key = &mut self.keys[k];
            if shaped
                && key.ease == Ease::Free
                && let (Some(b), Some(a)) = (&key.before, &key.after)
                && !lined_up(b, a)
            {
                key.split = true;
            }
        }
    }

    /// Frees the stretch after key `i` if its shape comes from the keys
    /// around it, before one of those changes.
    fn hold_shape(&mut self, i: usize) {
        let Some(next) = self.keys.get(i + 1) else {
            return;
        };
        let key = &self.keys[i];
        let open = key.after.is_none() || next.before.is_none();
        if key.ease == Ease::Smooth || (key.ease == Ease::Free && open) {
            self.free(i);
        }
    }

    fn marked(&self, picked: &[usize]) -> Vec<bool> {
        let mut marked = vec![false; self.keys.len()];
        for &i in picked {
            if let Some(m) = marked.get_mut(i) {
                *m = true;
            }
        }
        marked
    }

    /// Gives the marked keys new times, if they are still in order after.
    fn retime(&mut self, moves: &[bool], to: impl Fn(f64) -> f64) -> bool {
        let times: Vec<f64> = self
            .keys
            .iter()
            .zip(moves)
            .map(|(k, m)| if *m { to(k.at) } else { k.at })
            .collect();
        if times.iter().any(|t| !t.is_finite()) || times.windows(2).any(|t| t[1] <= t[0]) {
            return false;
        }
        for (key, at) in self.keys.iter_mut().zip(times) {
            key.at = at;
        }
        true
    }
}

fn key_last<V: Value>(keys: &[Key<V>]) -> Ease {
    keys[keys.len() - 1].ease
}

/// Turns `handle` to point straight away from `from`, and keeps its time.
fn in_line<V: Value>(from: &Handle<V>, handle: &mut Handle<V>) {
    if from.at != 0.0 {
        let by = handle.at / from.at;
        handle.value = V::from_parts(|p| from.value.part(p) * by);
    }
}

/// Whether two handles are one line through their key, near enough for
/// numbers that went through an `f32`.
fn lined_up<V: Value>(before: &Handle<V>, after: &Handle<V>) -> bool {
    (0..V::PARTS).all(|p| {
        let a = before.value.part(p) * after.at;
        let b = after.value.part(p) * before.at;
        (a - b).abs() <= 1e-5 * (a.abs() + b.abs())
    })
}
