# Level navigation: the duplicate paths, surveyed

Evidence for [studio-redesign.md](../studio-redesign.md#two-homes). Nothing
here states what the code does today; the design page does.

## 2026-12-07: every way to reach each thing

Commit `2b2067f058` (branch `rush/befb2d88`). Method: static reading of
`crates/apps/studio/src/ui/frame.rs`, `ui/frame/level_panel.rs`,
`ui/sidebar_tags.rs`, `ui/level_assets.rs`, `ui/level_editors.rs`,
`ui/library.rs`, `ui/light.rs`, `ui/light_env.rs`,
`viewport/daylight.rs` and `app/level_tab.rs`. Nothing was built or run.
To repeat it: check out the commit, open a level and count the ways to
reach each row's thing.

```text
 document strip:  ascension | Open level
 level tabs:      Scenario  Cine  Anim  HUD  Bitmaps  Models  BSP
 lens row:        Overview  Playtest  Light  Scripts  Fields  Bytes  Live  Patches
 in Overview:     Hierarchy | Tags
 footer:          Library  Map tags  All patches  Problems  Generate  Console
 Content menu:    Tag Repository, Map tags
```

| Thing | Paths at the commit | Count |
|---|---|---|
| The map's tags | Overview > Tags; the Map tags drawer; the Map tags column beside a tag; the Anim, HUD, Bitmaps and Models tabs (one type each) | 7 |
| A tag's editor | the Bench; a mini editor inside Anim, HUD, Bitmaps and Models, each with **Open full editor** | 5 |
| The scenario's fields | the scenario row in a tag list; the lens row's **Fields**, inside the scenario's own view | 2 |
| Cinematics | the **Cine** level tab; the **Cinematics** lens | 2 |
| The global library | the Library drawer; **Content > Tag Repository**; the Map tags drawer (the same widget, filtered) | 3 |
| The waiting edits | the All patches drawer; the Patches lens; the package's bench | 3 |
| The time of day | the viewport's time bar; the Light lens's timeline, presets, cycle type and day length; the Light lens's Sun strip; the viewport Lighting menu's Sun strip | 4 |
| A game dial (clouds, sky, fog, lightmaps) | the Light lens's Environment sub-panel; the Light lens's group of the same name below it | 2 |

Two paths were broken: `chain.open` of the scenario with the lens
`light` showed the fields window, and a model's primary lens showed the
same form as its Fields lens.

Each thing has one path on the design page; this table is what it
replaced.
