# Effect documents

Status: Partly built. The document, its timeline, its templates and Studio's calls over them are built. Studio's page over them is the [Effect screen](../../apps/studio/design/effect.md). The game has no method that plays an effect ([What the game needs](#what-the-game-needs)).
Code: `crates/tools/effect-edit/src/tag.rs` (`EffectTag`), `view.rs` (`Timeline`, `Item`, `EmitterView`), `edit.rs` (`Edit`), `place.rs` (`Place`), `clip.rs` (`Clip`), `curve.rs` (`Shape`), `drive.rs` (`Drive`, `CurveName`), `fields.rs` (`Field`, `Plain`), `templates.rs` (`Template`); `crates/apps/studio/src/app/effect_edit.rs`, `app/tag_record.rs`, `api/effect.rs` (`effect.*`).
Tests: `crates/tools/effect-edit/tests/effect.rs`; `api/effect/tests.rs` and `app/tag_record_tests.rs` in Studio.
Switch: none.

`effect-edit` holds an effect tag (`effe`) while a person changes it,
without a window: items on a line of time, their curves as keys, undo, copy
and paste. It reads no file, clock or game, and builds for wasm32. The
record layout is [effects.md](../../formats/tags/effects.md).

## Time

The game plays an effect's events one after another. Nothing in one event
overlaps the next, but for particles that outlive it and parts whose own
tag goes on.

```
event 0      wait      event 1                    wait   event 2
|##|...................|##########################|......|##|
 bang                   smoke, for as long as the          light
 scorch                 event lasts
```

| Item | Starts | Lasts |
|---|---|---|
| Sound, light, flare, decal, object, damage, light volume, trail (`parts`) | as its event starts | as long as its own tag says, which the owner passes to `EffectTag::timeline` |
| Particles (`particle_systems`), beam, push (`accelerations`) | as its event starts | its event, and then `Item::after`, a particle's longest life |

A wait and a length are each drawn between a least and a most, and the
timeline is drawn at the middle. An event with a chance under 1 is
sometimes skipped with its wait and its length, so what follows comes
early.

`Item::row` is the row to draw an item on: the items of a row are of one
kind and none covers another, and the rows of a kind are together.

### Dropping an item at a time

`Place::Time` finds or makes an event (`place::event_at`). The other events
keep their times.

| The time is | What happens |
|---|---|
| within half a tick of an event's start | the item joins it. Particles bring their length to an event where nothing goes on yet, and share the length of one where something does |
| in a wait, or past the end | the item gets an event of its own, and the next wait is shorter by as much |
| in an event that holds only parts | that event is cut in two |
| in an event where particles, a beam or a push go on | refused: the game can't do both |
| so near the next event that particles would run into it | refused, with the room there is |

An event that loses its last item goes, and its time becomes a wait. The
last event of an effect that loops stays, since its time is the loop's.
`play_once` takes the loop away and `loop_to` gives one: the timeline answers
`loops` beside `loops_to`.

## Editing

`EffectTag::apply` makes one `Edit`, one undo step, and answers where the
items it was about are now. A refused edit changes nothing and says why in
a sentence. `apply_run` is for a drag: each edit of a run starts again from
the effect as it was when the run began, so the whole move is sent every
time and a drag past six events leaves nothing behind in them. A run that
comes back to where it began leaves no undo step.

`copy` takes items with their curves, their times apart and the names of
their markers. `paste` puts them in any effect, and adds a marker the
effect has not got. A `Clip` stays in memory: it has no file form.

`write` answers the tag as opened, byte for byte, while nothing differs.
After a change the tag is encoded through its definition, and every curve
that was not changed keeps its bytes, the words the game never reads
included.

## Curves

A curve is a `Shape` over an input from 0 to 1, with the keys of
[key-curves](../../formats/key-curves/key-curves.md).

| `Shape` | The game's form |
|---|---|
| `Number`, fixed | constant |
| `Number` with `to` | the same, ranged: each value lies between the two by a second input |
| `Number`, one straight line | identity or linear |
| `Number`, up to three slopes or jumps | linear key |
| `Number`, two keys with an ease, or free with handles a third of the way | spline |
| `Colour`, one to four keys | the header's one to four colours, and a curve along them |
| `Wave` | periodic |
| `Other` | a type the game does not evaluate, or colours along a wave: the bytes stay, and `Edit::Function` sets them |

The game has room for no more than that. More keys are fitted with the
nearest three slopes or one cubic, and `fit` says how far off the result is,
so a curve editor can draw the game's own line beside the keys. A jump is
a slope a sixteen-thousandth of the input long. Transitions, exponents and
the second spline type read as the nearest keys, within 0.004 of their
height and the 256 steps of the game's own table; `CurveView::off` says how
near. `EffectTag::line` gives the game's values along a curve, or its
colours, for drawing.

`Drive` is what moves the curve: one of `INPUTS` along it, one between its
two values, and one added or multiplied in. `edit::feed` keeps two masks of
the emitter true to that. `input_mask` gains the inputs a curve reads, and
never loses one. `property_evaluation_mask` loses the bit of a size, colour
or alpha that reads a particle's own value, since that bit has the game
work it out once for the whole emitter.

## Templates

`Template` is an effect to start from (`EffectTag::new`) or to paste into
one (`paste_template`): blank, spark, explosion, smoke, muzzle flash and
teleport. The numbers are ours, not a retail tag's. The items name no tags,
because which particle, sound or light suits is the person's choice:
`Template::wants` has a line for each, and `EffectTag::notes` lists the
items with nothing chosen, which don't play.

A particle's picture and its own curves are in its `prt3`, which this
document only names.

## In Studio

`effect.*` of Studio's agent API reads and edits an effect of the open map
through this document
([Effects and shaders as documents](../../apps/studio/agent-api/agent-api-methods-assets.md#effects-and-shaders-as-documents)).
`app/tag_record.rs` reads the tag from the draft as a loose tag, with its
unsaved edits, and writes back the fields that differ as one undo step of
the tag. The length of a decal is read from its tag; a sound's is not, so
`Item::length` is left out for one.

## What the game needs

Nothing in the game starts an effect on request, so a change is seen when
the level next fires it. These are the pieces, in the order they build on
each other. The bench they serve is [benches.md](../../apps/studio/benches.md#6-effect).

1. **`effect.play`** `{effect, at, loop?, scales?}`, act, a method of the
   sim provider beside `audio.play`. `at` is a point and a direction, or an
   object with a marker: the retail script call `effect_new` (`0x2a1120`)
   only plays at a cutscene flag, so the call under it that takes a point
   has to be traced. It is made at the start of the next tick and answers
   the effect's datum. It is refused in a synchronous session where the
   effect makes an object or does damage, and otherwise it is presentation.
2. **`effect.stop`** `{id?}` ends one it started, or all of them: the end
   `0x177610`, for a loop.
3. **Looping.** A looping effect goes back to `loop_start_event` when the
   datum's flag bit 1 or 9 is set (`sim_effects::event::next_event`).
   `effect.play` sets it for `loop`. An effect that doesn't suit that is
   played again when it is gone.
4. **Changes while it plays.** A Field write reaches the running tag at the
   next tick. The clock reads each event as it starts and the emitters read
   their curves every tick, so a colour or a rate changes at once and a
   length at the next event. This needs no new method.
5. **Changes of shape.** A new event, item or marker, and a curve of another
   length, change the tag's arrays, which today waits for a map reload
   ([live-editors.md](../../apps/studio/live-editors.md), Shape). The edit
   arena needs to take an `effe`: stage the new arrays, end every live effect of the
   tag, swap its root's counts and pointers at a tick, then play it again.
   A live effect holds an event number, and its particle systems hold their
   entry, so swapping under one is not safe.
6. **Tags the map lacks.** `EffectTag::needs` lists every tag the effect
   names. One the running map does not hold needs a build and a reload, and
   `effect.play` says which.
7. **The same in Studio.** `sim_effects::particle::stepper::Stepper` steps a
   tag's particles with no game. It plays one event's systems. For the
   whole timeline it needs the event clock (`next_event`, the wait and the
   length), so that Studio's preview and the game step the same code.

## Not verified

- What an effect's `flags` and an event's `attachment_population` mean. The
  document keeps them and shows neither.
- The units of a part's `velocity_cone_angle` and `angular_velocity_bounds`,
  and of a push's angles.
- The names of waves 3, 5 and 7 to 11, which are the public ones. Their
  tables are in the game's program, so a preview without it draws them flat.

## Related

- [shader-documents.md](../shader-edit/shader-documents.md): the shader a
  particle or a beam draws with.
- [native-particles.md](../../engine/native-render/objects/native-particles.md):
  how the game draws the particles.
- [sim-effects.md](../../engine/sim-effects/sim-effects.md): how it steps
  them.
