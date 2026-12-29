# Where a tag is tried

Status: Built. The room is not seen in a browser.
Code: `crates/tools/try-range/src/lib.rs`, `src/spot.rs` (the stage and the places on it), `src/course.rs` (its shapes), `src/room.rs` (the room as a map), `src/kind.rs`. Tests: `cargo xtask test --lib -p try-range`.

`try-range` makes the grid room in which **Drive**, **Fire** and **Damage** try
a vehicle, a weapon or a thing with health. Studio on the desktop
([tags.md](../../apps/studio/design/tags.md)) and the page's disc worker
([web-play.md](../../apps/studio-web/web-play.md#trying-a-tag)) make the same one.

```text
 tag + the open level's maps --> room::Room::plan --> build --> ick_range.map
                                        ^
                    desktop: the Ground and Chief effects are put on here
```

- `Kind::of` says what can be done with a tag of a group.
- `Spot` is a place in the world with the stage laid from it: where the thing
  is made, where each `Part` (the ramp, the slope, the drop) starts it, and
  where the player stands.
- `Room::plan` keeps the level's other weapons to choose from, but for those
  that name a tag the level lacks or that was not taken exactly. The subject
  itself has to be whole: the build names the tag that is not.
- `room::plain` is the room with nothing put on it. The feature `build` adds
  `room` and `course`, with the crates that write a map. Studio's page leaves
  it out: its worker builds.

## Related

- `crates/tools/blockout-build`, which makes the shapes, and `crates/tools/starter-map`, which writes the map.
