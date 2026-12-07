---
name: xdash-screens
description: Use when designing or building any screen of the 3D replica of the original Xbox dashboard (xdash, web/src/xdash, the /dash pages), or a mock for one. Covers the rules (go by the retail data, mark every value's source, ship numbers only), where the retail references are and how to read them, the study, mock, sign-off and slice process, the engine pieces to reuse, and the owner's past corrections.
---

# Build a screen of the dashboard replica

The owner wants one dashboard that is an exact replica of the 2001 Xbox
dashboard, rebuilt from the retail numbers. The main menu and the Games
screen are built (`docs/live/web/xdash.md`), and the account flows are
designed. The work that went wrong was set by eye: "shooting in the dark".

## The rules

- **Go by the data.** Use sources in this order:
  1. retail xip meshes, xap transforms and scripts, the Theseus material
     table, and textures measured as numbers;
  2. the owner's captures and the retail video frames;
  3. by eye, only where neither has the value (pointer hover, which retail
     lacks).

  When something looks wrong, find the data that explains it. The Games
  row panels got a by-eye left fade. The data has no fade on them: the
  fades are the backings' mask textures, and the panel's left end sits at
  the pod ring's outer radius.
- **Mark every value** in comments, values tables and reports: `[data]`
  (file and line), `[derived]` (its inputs), `[capture]` (which one, how
  measured), or `by-eye` (why). Keep the by-eye list in xdash.md "Rules and
  limits" current and short. Brief subagents the same way.
- **Numbers only.** No retail file ships or is committed: no mesh, texture,
  font, sound, xip or capture. `web/public/_ref/` and the xips stay
  uncommitted (`THIRD_PARTIES.md`, xdash.md "Evidence").
- **Never commit images.** Stills and sheets go to `$RUSH_KEEP` and onto
  the GitHub issue or PR (`gh pr comment --attach`).
- **Show the design before building.** The owner signs off a mock beside
  the reference first.

## The references (absolute paths: worktrees lack `_ref`)

K = `/Users/afr/.config/agtop/keep/h2r-876d8152/16719038`. These are kept
in `$RUSH_KEEP` and expire 30 days after the last touch.

- **Xips:** `K/xdash-ref/xips/` (the owner's console) and `xips-extra/`
  (MrMilenko/Theseus `Data/Xips/`). An XIP0 archive holds a scene's
  scripts, XPR0 textures and meshes (`K/xdash-ref/theseus/XIP.md`).
  `python3 -I K/xdash-ref/xip.py <file.xip> [outdir]` lists it or unpacks
  it. The `x_*.xap` files are the level scripts: states, inputs, flights
  and sounds. `x_default.xap` defines the levels.
- **Unpacked scenes:** `K/xdash-ref/unpacked/<xip>/default.xap`, with a
  `.list` per xip and `unpacked/outlines.txt`.
- **Parsers:** in `K/xdash-ref/tools/`, run with `python3 -I`:
  - `outline.py`: a scene's nodes, with line, depth, DEF and transform;
  - `mesh.py` and `verts.py`: a mesh's bounds, FVF and vertices;
  - `rast.py`: renders meshes with their materials, flat or through a
    level's viewpoint;
  - `xpr.py`: decodes and measures a texture;
  - `masks.py` and `maskshape.py`: mask contours and alpha profiles;
  - `edges.py`: edges along a capture's row or column.
- **Captures:** `/Users/afr/Source/github.com/0xdeafcafe/h2r/web/public/_ref/`:
  - `retail-web-*.png` and `concept-*.jpg`;
  - `video/fNNN-SS.Ss.jpg`, 80 retail frames 0.5 s apart, for
    transitions.

  The owner's account captures are in `K/account-design/ref/`. The create
  capture is a photo stretched from 4:3 to 16:9; unstretch it first.
- **Theseus:** `K/xdash-ref/theseus/`. `SceneGroups.md` has levels,
  transforms and projection; `ShapeRender.md` the draw state;
  `materials_retail.inl` and `materials.cpp` the material table and kinds;
  `vs_ff.sc` the falloff.
- **A worked example:** `K/account-design/`. `study.md` covers scenes,
  scripts and sounds; `construction.md` how retail builds each widget;
  `values.md` every value, marked; `design.md` the screens and slices.

## The process that worked

1. **Take apart how retail builds the matching widgets.** Model it on
   `construction.md`. Record each widget's meshes and nesting, materials,
   selection swap, text nodes and textures. Then write a recipe per
   screen. Retail draws no lines: an "outline" is the bevel of a
   chamfered slab under a falloff material. Highlight is a material or
   texture swap, never a move. Draw order is node order. Find the level
   the screen lives on and use its viewpoint. If the data has nothing,
   say so. Create account, for one, runs in the separate online
   dashboard, which isn't in our set.
2. **Mock it in the prototype.** Use worktree `.claude/worktrees/acct-proto`
   (`web/src/acctproto/`, built by `K/account-design/proto-tools/rebuild.sh`).
   Make a labelled comparison sheet: the retail capture beside ours, tile
   by tile, with close-ups of small widgets. The `grab-*.js` scripts there
   make them. Save to `$RUSH_KEEP` as `sheet-N-<what>.webp`.
3. **The owner signs off.** Ask about concrete options. Revise and make a
   new sheet until approved, and fold each answer into the design.
4. **Build in slices on master.** Each slice is one commit with:
   - a unit test in `web/test/` (`cd web && bun test test/xdash.test.ts`);
   - stills against the capture via `web/xdash.html?ref=<file in _ref>&split=`;
   - xdash.md updated in the same commit;
   - measurements in a dated note in `docs/live/web/notes/`.
5. **Self-check before reporting.** Open the sheet at full size and compare
   each tile with its capture: proportions, perspective, place on screen,
   text fit. Report the gaps you see; don't report "matches" without
   checking.

## The engine pieces to reuse (`web/src/xdash/`)

- `scene.ts`: `createXdash`, the screens (`XdashScreen`), viewpoints,
  `goTo`, and the A and B pods' boxes and hover (`pods`, `hoverPod`).
- `level.ts`: each screen is a level at its own world place, with a
  viewpoint and shell. It has the 1 s flight (`settle`), the 0.75 s
  crossfade and `fadeWithLevel`.
- `layout.ts`, `parts.ts`, `menu.ts`: the main menu's scene tree, its parts,
  and `transformMatrix` for a xap transform.
- `falloff.ts`: the falloff material, with the retail colours in `MATERIALS`.
- `materials.ts`: the main menu's materials, `pulse`, `gameHilite`,
  `HOVER` and `FLASH`. `hiliteTextures.ts`: GameHilite_01 and the outline
  texture, painted from `xpr.py` numbers.
- `kit.ts`: `Builder`, which makes glass panels, list bars (`BarState`),
  tubes, pods and words, and `pictureRig`.
- `text.ts`: the heading and body faces, `CAP`, `BODY_CAP` (0.58 of a line),
  `LINE_DROP`, and `layoutBody`, which wraps at a Text node's width.
- `filesLayout.ts`, `filesParts.ts`, `filesMaterials.ts`: the Memory_Files2
  scene, its parts and its materials (`BACKINGS`, the mask backings).
- `games.ts`: the Games screen as a level (`FILES_LEVEL`). `GridSelection`
  moves through rows with gaps; `emptySlot` makes a "None yet" slot.
- `web/src/dash/XdashMenu.tsx`: unseen buttons over the bars and pods, for
  pointer and screen reader. Hover lights a pod; a click is A or B.
- `web/src/dash/dashSound.ts`: the synthesised sounds. No retail sound ships.

## The owner's taste: misses not to repeat

- **Flat 2D "looks nothing like it".** Everything lives in the 3D world,
  inside the wall, with the orb.
- **Panels too tall, too big or at the wrong angle.** The create panel was
  "ugly" because it borrowed another screen's camera. Take the retail
  level's viewpoint, fit the size and place with it, and compare the
  height-to-width ratio and screen position with the capture in numbers.
- **Widgets that don't match retail's construction.** The inputs didn't
  match account recovery's. Build the label plate over its value bar, the
  slim lit bar in the bracket, and the YES/NO pair the way retail does.
  Lookalikes measured off a capture aren't enough.
- **Info and hint panels that "look off".** Get their angled shape, their
  join to the main panel, their height beside the YES/NO row, their fill,
  and the small three-line text from the data or the capture.
- **Mechanical geometry and loose text.** The owner liked retail's create
  panel for "the angle of the lines, the way the text fits in the card"
  and called ours "shit". Retail uses short, steep chamfers, not long,
  shallow slopes. A label plate is shorter than its value bar, which is
  offset right with its own cut end, so the two aren't stacked at the same
  width. Text fills its bar: the heading glyphs are wide, thin-stroked and
  widely spaced. YES and NO are thin bars with square ends, and the frame
  lines are thin and even. Overlay ours on the capture at the same scale
  and check every edge before showing it.
- **Too big, and text out of its field.** The sign-in code was "way too
  big". Check that the longest string fits its width.
- **Buttons that look broken.** CONTINUE was a lump over the panel's edge,
  with a pod's tubes showing through it.
- **By-eye fades and shadows.** A shadow was too intense and didn't fade.
  Fades are mask textures, so measure them.
- **Transitions.** Reproduce them from the scripts and the video (main menu
  to Memory). Check the last frames of a flight, tall aspect ratios (no
  breaks at the top or bottom), and sound on moves and flights.
- **Real data.** Show real rows. Empty lists keep a "None yet" slot.

## Practicalities

- **Dev server:** `cd web && bun run dev` (Vite on http://localhost:5174).
  The dashboard is at `/dash`, Games at `/dash/games`, and the harness at
  `/xdash.html`.
- **Stills:** chrome-devtools `resize_page` to the capture's aspect, then
  `take_screenshot` into `$RUSH_KEEP`.
- **Docs:** keep `docs/live/web/xdash.md` and `dash-concepts.md` current, and
  run `python3 scripts/docs-check.py <docs touched>`.
- **Off limits:** never `cargo test` (use `cargo xtask test -p`). Never
  commit `ship/deploy/live/.env` or `web/public/_ref`.
