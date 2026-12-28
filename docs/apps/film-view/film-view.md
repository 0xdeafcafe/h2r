# A film's scene as one picture

Status: Partly built. A film's lights do not light a level's own walls and floor, and bodies cast no shadow on each other.
Code: `crates/apps/film-view/src/lib.rs` (`FilmView::draw`), `wardrobe.rs` (reading), `pose.rs` (who stands how), `cast.rs` (people and props in the frame), `ground.rs` (the stage's floor and shadows), `place.rs` (a level), `finish.rs` (focus, outline, bars). Studio's side: `crates/apps/studio/src/app/film/scene.rs`. Tests: in the same files.
Switch: none.

```text
 Moment ─> Wardrobe: models, animations ─> pose::stand ─> CastLayer ─┐
       ├─> Ground: the floor and its shadows, or Place: a level ─────┼─> one frame, one depth
       └─> View: lens, tilt, shake ───────────────────────────────────┘        │
           Picture <─ Finish: focus, outline, marks, fade, bars <──────────────┘
```

`FilmView::draw` takes a [`Moment`](../../tools/film-stage/film-stage.md) and a
size and gives a texture. People, props and what is behind them are layers of
one `level_frame::LevelFrame`, drawn by the game's renderer into one depth
buffer, so a person can stand behind one thing and in front of another.

## Why this renderer

| Way to draw | Several posed bodies | Game materials | One depth with a level |
|---|---|---|---|
| Object stages (`HostObjects::stage_sorted`), used here | yes | yes | yes |
| Model preview (`preview`, `Portrait`) | yes | base maps alone | no |
| People over a cinematic (`Ghost`) | yes | base maps alone | drawn over the level |
| `hot-render`, `material-look` | one surface | yes | no |

## What waits and what does not

| Call | Waits | Says |
|---|---|---|
| `draw` | never | `Picture::reading`: what a later picture will have; `Picture::missing`: what none will |
| `draw_whole` | for all of it, up to its limit | an error that names what it still waits for |
| `read` | for the picture | rows of RGBA |

A person or a prop is drawn in the variant its `Moment` names, or in the
object's usual one: the variant's own head, helmet and armour
(`HostObjects::dress`), and the colours the object has for it
(`level_objects::host::change_colours_in`), which are all that tells the
ranks of the elites and the grunts apart. A thing a variant carries, such as
a jetpack, is not drawn.

One thread a map reads models and animations, and a level is read by
[level-view's reader](../studio/level-view.md). While a level has nothing to
show the picture is the empty stage.

## In a page

Built without the `levels` feature the crate starts no thread and opens no file. Whoever draws hands in `Discs` (the open level's files, and reads that say "not yet") and gives the level behind the film with `FilmView::behind`, read elsewhere. `draw_when_whole` gives a picture or nothing yet, and `take` gives its rows a few frames later (`Taken::rows`), since a page cannot wait for the device.

## Light

| Where | Film's lights | Shadows |
|---|---|---|
| Bodies | two strongest and the rest from all round | none of each other's |
| Grid and plain stage | up to eight | four lights, softer the further from what casts them; darker close under a thing |
| Bodies in a level | the two strongest of the level's and the film's | the level's own, on its floor |
| A level's walls and floor | none | the level's own |

A light of strength 1 draws a material as its own maps have it.

## Sizes

`Quality::Best` draws the scene larger than the picture, twice at most and to
4,800 pixels on the longer side, then makes it smaller. The blur's width is a
share of the picture's height, so a small and a large picture look the same.

## Draw one from a file

```sh
film-view --moment crates/apps/film-view/scenes/stage.json --size 1280x720 --out stage.png
```

`--opening` stands the stage in the view that its level opens on, and says
where that is. `--again 60` says how long one picture takes. The scene files
hold names and numbers alone.

## In Studio

`film::scene::moment` turns `short_film::Frame` into a `Moment`, and
`film::scene::Levels` gives the open level with its edits and the rest from the
disc.

## Not verified

- Pictures, timings and the look of the blur at 3840 by 2160: no run is on record.
- The direction of a film's camera roll against `Camera::tilt`.
