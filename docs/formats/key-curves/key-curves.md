# Keys and curves

Status: Partly built. Built: the crate. Design: the timelines that use it.
Code: `crates/formats/key-curves/src/` (`Curve`, `Keyed`, `Steps`).
Switch: none.

A value that changes over time is a list of keys and a rule for getting from
each key to the next. The cinematic editor, effects, sound and animation
share this one crate, so a key means the same thing in each.

```
 Keyed<V> ── Fixed(V)            the same all the time
          └─ Curve<V>            before ‹ key ── ease ── key ── ease ── key › after
                                              handle ┘ └ handle
 Steps<T>    a choice, a name or a flag, held from key to key
```

| Rule | Code |
|---|---|
| `V` is `f32`, `f64`, or an array of either. The parts of an array share their key times and eases | `Value` |
| Time is an `f64` in the caller's unit. The crate never rounds it to ticks | `Key::at` |
| A value depends on the keys and the time alone, so scrubbing back gives what playing gave | `Curve::at` |
| A key's own time gives the key's own value, exactly | `Curve::inside` |
| Only add, multiply, divide, square root and rounding are used, so a browser and a Mac give the same bits | `bezier.rs` |

## Eases

A key's ease shapes the stretch up to the next key.

| Ease | In a file | What it does |
|---|---|---|
| Step | `step` | holds, then jumps |
| Linear | none, or `linear` | a straight line |
| Smooth | `smooth` | rounds the corners at the keys, is flat at a peak, and never passes a key's value on the way |
| Ease in | `ease_in` | leaves slowly, arrives at speed |
| Ease out | `ease_out` | leaves at speed, arrives slowly |
| Ease in and out | `ease_in_out` | slow at both ends. It is the `smooth` of a recording's curve (`hs::recording_curves::Interp::Smooth`) |
| Free | `free` | follows two handles, this key's `after` and the next key's `before` |

A handle is a time and a value measured from its key. One that reaches past
the neighbouring key is shortened to it and keeps its line, so time never
runs backwards. One that isn't there follows Smooth. The two handles of a key
stay in one line unless the key is `split`.

`Curve::before` and `Curve::after` say what happens outside the keys.

| Beyond | In a file | What it does |
|---|---|---|
| Hold | none, or `hold` | the end key's value |
| Carry on | `carry_on` | a straight line at the speed it had |
| Repeat | `repeat` | plays again |
| Repeat and add | `repeat_add` | plays again from where it got to |
| Ping pong | `ping_pong` | plays backwards, then forwards |

## In a file

A fixed value is written as itself. A keyed one is a map with `keys`.

```yaml
focal: 35.0
position:
  keys:
  - at: 0.0
    value: [1.0, 2.0, 0.5]
    ease: ease_in_out
  - at: 90.0
    value: [4.0, 2.0, 0.5]
  after: ping_pong
```

Reading refuses no keys, two keys at one time, keys out of order, a number
that isn't finite, a handle on the wrong side of its key, and an unknown
field (`Problem`). Keys out of order are not sorted, so a file that opens is
saved as it was.

## Edits

Every edit leaves a curve that can be read back.

| Edit | Code |
|---|---|
| Set the value at a time, adding a key if there is none | `Curve::set` |
| Add a key without changing the shape. An eased stretch becomes two free ones | `Curve::insert` |
| Move a group of keys. They stop a gap short of a key that stays put | `Curve::shift` |
| Spread keys about a time, and run a curve backwards | `Curve::stretch`, `Curve::reverse` |
| Copy keys and paste them at a time | `Curve::copy`, `Curve::paste` |
| Change an ease. Going to Free keeps the shape and gives it handles | `Curve::set_ease` |
| Pull a handle, and split or join a key's two | `Curve::set_handle`, `Curve::set_split` |
| Key and unkey a property. Without its last key it is fixed again | `Keyed::key`, `Keyed::unkey` |
| Turn recorded samples into few keys within a tolerance | `Curve::from_samples` |
| Make an angle take the short way round | `Curve::unwind`, `nearest_turn` |

`Curve::bounds` gives a graph its limits and `Curve::slope` its speed.

Speed along a path is separate from the path's shape: the path is a curve in
space, and a `Curve<f64>` says how far along it to be at each time.
