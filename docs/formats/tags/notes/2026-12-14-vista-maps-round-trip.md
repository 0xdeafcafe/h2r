# Vista maps: round trip, and against the Xbox tag store

Date: 2026-12-14. Commit: `4fb63be26a` (tests in `crates/formats/vista-mcc-tags/src/disc_tests.rs`).
Maps: the three Halo 2 Vista maps of `disc/h2pc/` (`mainmenu`, and the two
multiplayer maps Vista added), read only. Store: the owner's installed Xbox
tag store (`<data>/tags`, 39 maps), read only.

Reproduce:

```sh
NEXTEST_SUCCESS_OUTPUT=immediate H2_VISTA_MAPS=disc/h2pc H2_TAGS="<data>/tags" \
  scripts/agent-build cargo xtask test -p vista-mcc-tags --disc -E 'test(the_owners)'
```

The page these results support is [vista-mcc-layouts.md](../vista-mcc-layouts.md).

## Laid out again

`the_owners_maps_lay_out_again_as_the_same_tags`: every tag reads back the
same from the rebuilt image, and the checksum is valid.

| Map | Own tags | Shared slots | Tag data, retail | rebuilt | File, retail | rebuilt |
|---|---|---|---|---|---|---|
| main menu | 1504 | 0 | `0x539000` | `0x56f000` | `0x3a3c200` | `0x3a2c000` |
| multiplayer 1 | 229 | 4602 | `0x29c000` | `0x2a3000` | `0x19e8200` | `0x19ed000` |
| multiplayer 2 | 329 | 4720 | `0x2f6000` | `0x303000` | `0x2503400` | `0x250e200` |

Three things the first runs showed, all in the code since:

| Finding | Where |
|---|---|
| The main menu names its own resources with selector 1, so a rebuilt shared cache copies them in and writes its own selector | `lay.rs` `raw_ref`, `vista-mcc-map/src/build.rs` `raw` |
| `matg` locale pointers carry a selector on Vista; their lengths come from the locale descriptors | `source.rs` `raw` |
| Animation data is 16-byte aligned (as the [jmad note](2026-12-14-jmad-vista-mcc-form.md) counted) | `edits.txt`, `replace vista jmad` |

## To the Xbox layout and back

`the_owners_tags_convert_to_the_xbox_layout_and_back`, all three maps: 2062
tags of 65 groups.

| Outcome | Tags | Groups |
|---|---|---|
| Back the same | 1136 | 61 groups, `jmad` (11) among them |
| Back without what Vista added | 775 | `bitm` 763 (root `+0x4c`), `shad` 11 (root `+0x54`), `hudg` 1 (training strings) |
| Refused: take the tag from the target | 151 | `spas` 71, `vrtx` 79, `mcsr` 1 |
| Failed | 0 | |

## Shared tags the multiplayer maps name

`the_owners_maps_against_the_xbox_tag_store`: the tags of the shared map
that own tags refer to, and how many the Xbox store holds under the same
group and name. An import takes these from the store.

| Map | Named | In the store | Missing |
|---|---|---|---|
| multiplayer 1 | 289 | 281 | `vrtx` 6, `scen` 1, `ssce` 1 |
| multiplayer 2 | 310 | 303 | `vrtx` 4, `bloc` 1, `scen` 1, `spas` 1 |

No `vrtx` name matches: Vista's vertex shaders are other tags under other
names. The other five missing tags are content Vista added to its shared
map.

## Own tags against the store's tag of the same name

Each own tag taken to the Xbox layout with `to_xbox`, compared with the
store's tag of its group and name with raw resources left out. "Same
shape" is every node's element size and count equal with other bytes or
fields; "other shape" is a different node list. The store's tag can be
another build of the tag (a main menu's copy against a level's), so only
"same" proves a conversion; the other columns bound what is left to
explain.

| Map | Own | Named in the store | Same | Same shape | Other shape | Refused |
|---|---|---|---|---|---|---|
| main menu | 1504 | 1290 | 363 | 736 | 141 | 50 |
| multiplayer 1 | 229 | 154 | 32 | 91 | 25 | 6 |
| multiplayer 2 | 329 | 261 | 35 | 154 | 67 | 5 |

Main menu, by group (named, same, same shape, other shape):

| Group | Named | Same | Same shape | Other shape |
|---|---|---|---|---|
| `sily` | 92 | 92 | 0 | 0 |
| `jpt!` | 22 | 22 | 0 | 0 |
| `lsnd` | 18 | 18 | 0 | 0 |
| `ligh` | 11 | 11 | 0 | 0 |
| `foot`, `lens` | 7, 7 | 7, 7 | 0 | 0 |
| `scen` | 6 | 6 | 0 | 0 |
| `udlg` | 5 | 5 | 0 | 0 |
| `colo`, `deca` | 4, 4 | 4, 4 | 0 | 0 |
| `snd!` | 37 | 35 | 2 | 0 |
| `effe` | 28 | 22 | 6 | 0 |
| `pmov` | 17 | 14 | 2 | 1 |
| `coll` | 6 | 5 | 1 | 0 |
| `bitm` | 472 | 0 | 458 | 14 |
| `unic` | 101 | 0 | 101 | 0 |
| `mode` | 15 | 0 | 15 | 0 |
| `hlmt` | 12 | 0 | 12 | 0 |
| `wgit` | 84 | 24 | 44 | 16 |
| `shad` | 102 | 15 | 33 | 54 |
| `stem` | 50 | 9 | 22 | 19 |
| `skin` | 34 | 11 | 7 | 16 |
| `jmad` | 11 | 0 | 0 | 11 |
| `matg`, `sbsp`, `scnr`, `sfx+`, `wgtz`, `wigl`, `eqip` | 1 each | 0 | 0 | 1 each |

Reading:

| Groups | Means |
|---|---|
| All or nearly all the same (`sily` to `coll`) | the copy groups convert exactly on real tags |
| `bitm`, `mode`, `unic` same shape | the layout holds; the bytes that differ are sizes, offsets and formats of the platform's resources |
| `shad` and `stem` other shape for half | Vista's templates and the shaders compiled against them are other data, not a layout change: an import cannot keep a Vista `shad`'s compiled part with an Xbox template |
| `jmad` other shape | not explained: the Xbox form `vista_mcc_anim::from_vista_mcc` makes groups animations its own way, so a different node list is expected, but the content has not been compared |
| `wgit`, `skin`, the single tags | the main menu's screens and globals differ between the games |
