# Button icons for the device in use

Status: Built. Unit tested on synthetic fonts; the game's own text path is under "Not verified".
Code: `crates/games/h1-tags/src/weapons/`, `crates/games/h1-assets/src/glyphs/`, `crates/extensions/game-core/src/icons.rs`, `crates/extensions/game-core/src/title_prompt.rs`, `crates/formats/font/src/icons/`, `crates/platform/input/src/active.rs`, `crates/platform/input/src/control_sets.rs`. Tests: listed under "Tests".
Switch: `H2_ICONS` (`--icons`), see [switches.md](../../runtime/switches.md).

Halo 2 draws button prompts ("Press X to pick up", the menu legends, the
on-screen keyboard's shortcuts) as glyphs in its fonts. They show the original
Xbox pad. This page says where those glyphs are, and how the runner shows
the pictures for the device the player last touched. The **Buttons** page in
ick lets a package provide its own controller set.

```sh
h2 play disc.iso --icons auto|xbox|xbox360|playstation|keyboard|remote|steam
H2_ICONS=playstation h2 run disc.iso ...
```

`auto` is the default in `h2 play`. `h2 run` changes nothing unless `H2_ICONS`
is set, so headless runs and benchmarks see the retail fonts.

The built-in sets use shapes in `crates/formats/font/src/icons/`. No disc
glyphs or vendor artwork are stored in the repository. The game adds the
pictures to its in-memory copy of each font as it opens it.

## The retail glyphs

Read from the disc with a scratch tool over `crates/formats/font` (the format is in
[fonts.md](../../formats/font/fonts.md)); `h2 font <iso> conduit-16 <text> --glyph-colors` draws
any of them. The text scanner treats U+E000 to U+E3FF as its icon range. Every
font file on the disc, the Asian ones included, maps the same pictures at the
same code points:

| Code point | Picture |
|---|---|
| U+E100 to U+E103 | A, B, X, Y |
| U+E104, U+E105 | Black, White |
| U+E106, U+E107 | left trigger, right trigger |
| U+E108 to U+E10B | d-pad up, down, left, right |
| U+E10C, U+E10D | Start, Back |
| U+E10E, U+E10F | left stick, right stick |
| U+E110, U+E111 | left stick click, right stick click |
| U+E12C to U+E12E, U+E12F to U+E131 | left and right stick press animations, three frames each |

The rest of the range holds other things: emoticons and small symbols
(U+E000 to U+E008), team colour swatches (U+E010 to U+E027), medals in colour
and in outline (U+E033 to U+E099) and weapon outlines (U+E112 to U+E12B).
Unused code points up to U+E3FF all point at one filler record (a box), or at
nothing in `arial-*` and `fixedsys-9`. Nothing on the disc uses U+E200 or above.

How they are stored, in the HUD and menu fonts (`conduit-*`, `handel_gothic-*`,
`MSLCD-14`):

| Glyphs | Size | Colour | Stream |
|---|---|---|---|
| A, B, X, Y | 16 x 18 | a shaded ball in the button's colour, light letter; 36 to 70 distinct 12-bit colours, all 16 alpha levels on the edge | 560 to 640 bytes, mostly literal words |
| Black, White, Start, Back | 16 x 18 | grey shaded balls (12 to 17 colours); Start and Back carry a light triangle | 450 to 510 bytes |
| Triggers | 45 x 19 | **both** triggers side by side, the one meant lit and the other faint; white only | about 325 bytes |
| Sticks | 38 x 19 | both sticks, one lit; the click pictures add a solid outline to the lit one; white only | 240 to 265 bytes |
| D-pad | 16 x 18 and 9 x 18 | a plain white triangle | 30 to 36 bytes |

- Every icon has `x_offset` 0, `advance` equal to its width and `y_offset`
  equal to the font's ascent, so its top sits on the ascent line.
- The white-only pictures use just the eight alpha levels a run byte can carry
  (0, 3, 4, 7, 8, 11, 12, 15 of 15), so they need no literal words. The faint
  member of a pair is alpha 3 with a 4 edge; the lit one is 8 with 11 to 15 on
  its edge. Being white, they take the colour of the text they sit in. The
  coloured ones are drawn in their own colours.
- All of them are compressed with the scheme in [fonts.md](../../formats/font/fonts.md); none is
  stored as plain rows.
- Sizes vary a little by file: `handel_gothic-11` has 16 x 16 face buttons, and
  `handel_gothic-14` and `MSLCD-14` have shorter d-pad arrows (16 x 11) and
  18-pixel pairs. `arial-*` and `fixedsys-9` (not used by the HUD) have older
  single-control pictures for triggers and sticks, in colour, and lack
  U+E12C to U+E130.

## What each set shows

A set replaces only what differs from the Xbox pad. Where the retail picture is
already right for the device it stays, which is the best match for style there
is.

| Xbox control | Xbox 360 | PlayStation | Keyboard and mouse |
|---|---|---|---|
| A, B, X, Y | retail (same colours and letters) | cross, circle, square, triangle | the bound key or mouse button |
| Black | right bumper | R1 | bound key |
| White | left bumper | L1 | bound key |
| Triggers | retail pair | labelled L2/R2 pair | bound key or mouse button |
| Start, Back | retail (triangles) | Options, Share | bound key |
| Sticks | retail pair | retail pair | "WASD"-style cap, or the mouse for look |
| Stick clicks | retail | retail (L3, R3) | bound key or mouse button |
| D-pad | retail | retail | bound key |

Style rules, taken from the retail glyphs:

- **Face buttons** (PlayStation): a ball shaded like the retail A, B, X and Y,
  with a thin bevel and a small upper-left highlight, in the button's colour (blue,
  red, pink, green), 16 pixels wide, with the symbol in a light tint as the
  retail letters are. Options and Share are dark balls with a white mark, as
  the retail Start and Back are.
- **Bumpers** (360, PlayStation and Steam): both bumpers side by side with
  the one meant lit, as the retail glyphs show triggers and sticks, in white
  at the same alpha levels, so they take the text colour. The pair is 45
  pixels wide and carries LB/RB or L1/R1 labels; PlayStation triggers carry
  L2/R2. The inactive side stays faint. Labels keep their orientation when
  the active side changes.
- **Keys**: a light cap shaded like the retail White button, with a dark rim,
  a lip along the bottom and the key's name in a 5 x 7 letter set drawn for
  this project. **Mouse buttons**: a mouse from above in the same shading with
  the button lit in amber; mouse look shows the mouse between two arrows.
- Every icon takes the height and vertical offset of the retail glyph it
  stands for in that font, and its advance is its width, so it sits on the
  line where the retail one does. Widths differ (a "SPACE" cap is 37 pixels;
  the retail trigger pair is 45), and the game lays text out from the advance.

There is no Guide, PS or touchpad picture: the game has no code point that
means them.

**Apple TV remote** (`remote`, tvOS; [tvos.md](../../apps/h2host/tvos.md)). It replaces only
what the remote has, as its menu mapping (`input::backend::game_controller::remote`)
uses it, and every other button keeps the retail Xbox glyph:

| Xbox control | Remote picture |
|---|---|
| A | the clickpad: a faint ring with a filled centre |
| D-pad up, down, left, right | the clickpad ring with that quarter lit and a band inside it |
| B | a "<" back chevron in a faint ring |
| Start | play/pause: a triangle and two bars |

All four are white at the retail alpha levels, like the d-pad glyphs, so they
take the text colour. They are plain geometry: no Apple artwork or logo.
`auto` picks the set when the remote was the device last used (its pad name,
`Apple TV Remote`, is `input::active::DeviceKind::Remote`).

**Steam Controller** (`steam`). Its A, B, X and Y sit where the Xbox pad's do
and its triggers are analog, so those keep the retail glyphs. It replaces the
rest:

| Xbox control | Steam picture |
|---|---|
| Black, White | the LB/RB bumper pair, as the Xbox 360 set draws it |
| Start | a ">" chevron in a faint ring |
| Back | a "<" chevron in a faint ring |
| D-pad up, down, left, right | the clickpad ring with that quarter lit (a click on the left trackpad) |
| Right stick, right stick click | the clickpad with a filled centre (the right trackpad) |

All are white at the retail alpha levels, so they take the text colour, and
plain geometry: no Valve artwork or logo. `auto` picks the set when a Steam
Controller was the device last used (its pad name, `Steam Controller`, is
`input::active::DeviceKind::Steam`).

### Package button sets

With `auto`, the last enabled set matching the player-one pad's full device
name takes priority. Matching ignores surrounding spaces and ASCII case.
Leave the device name empty to keep a set for editing. A keyboard or mouse
action switches back to keycaps. A fixed `--icons` choice overrides the
pictures while the package's input mapping stays in effect.

Each tile belongs to an Xbox control. **Pressed by** selects the physical
control that feeds it and swaps the displaced assignment. For example, if
physical B feeds Xbox A, put the picture you want for Select on the A tile.
The input layer applies the swap once. The font lookup still uses A.

A tile can use an uploaded picture or copy the same control from a built-in
set. A missing tile shows the Xbox glyph. Changes to package pictures take
effect on the next launch.

### Which button a prompt shows

The game chooses the button code point before the font lookup. The runner
maps that virtual Xbox control to the physical input driving it. Prompt
icons follow layout changes when the game updates the code point. Hardcoded
prompts need fixing where the game emits them.

- pads: `crates/platform/input` maps the right bumper to Black and the left to White,
  so Black draws the right bumper (RB, R1) and White the left;
- keyboard: the first input bound to the control in the user's bindings
  ([input.md](input.md), `--bindings`). A stick shows its four keys as one cap
  when each has a one-character name ("WASD", "IJKL"), otherwise its "up" key.
  With no keys on the right stick and mouse look on, it shows the mouse. A
  control with nothing bound shows a dash cap, rather than suggesting a
  physical button that cannot be pressed.

### Menu keys

While a menu owns the pad (`input::pointer::menu_up`), the keyboard pad
presses B with Escape and Backspace and A with Enter
([input.md](input.md), "Menu keys"). The keyboard set follows it: Back (B)
shows an ESC cap there, at U+E292. The labels come from
`game::icons::menu_key_labels` (the first menu key of each button the
layer relabels); `font::icons::menu_replacements` draws them beside the
sets (`font::icons::MENU_KEY_UNITS`). In gameplay B shows its binding (V).

A keeps its binding's cap (SPACE) in menus. Space selects everywhere,
gameplay included, and it is the key the title names, so the prompts and
the title agree; Enter selects as well but is not shown. A pad in a menu
keeps its own glyphs, and the Theater's playback page (`Icons::keyboard`)
has no menu layer.

### The title prompt

The title screen's "PRESS START TO CONTINUE" is string `start_screen_0`
(`0x0e001811`, the first of the two strings of the `unic`
`ui\screens\game_shell\start_screen\start_screen` in `mainmenu.map`;
`h2 strings mainmenu --tag ui\screens\game_shell\start_screen\start_screen`).
The screen also takes A. So while the keyboard set is showing,
`game::title_prompt` answers that id through the localized-string lookup's
providers (`community_variants`' hook on `0x1a0180`, which boot and the
browser's `services::attach` both install) with "PRESS SPACE TO
CONTINUE".

The word is A's keycap label from the bindings
(`Icons::keyboard_select_word`). A mouse button on A gives its glyph,
U+E100, which draws the mouse; nothing bound to A keeps the retail text.

The answer is decided by the retail text itself. The hook reads the text
the lookup would copy, from the same `unic` (the datum in `eax`) and the
same language table, and answers only when it is the English "PRESS START
TO CONTINUE". String ids are numbered per map, so another map's
`0x0e001811` has other text and is left alone, and so is every other
language's prompt.

The table is the cached language's (`0x47ff38`) or,
before that is cached, the one resident table: the map load (`0x18ec60`)
caches the language and then loads only that language's table
(`0x1a01e0`). With no table resident the lookup copies nothing and so does
the hook. A pad keeps "START".

## How it works

Two parts, both in `crates/extensions/game-core/src/icons.rs`.

**1. The fonts get every set.** `vfs::RewriteBackend` wraps the disc. When
the game opens a file under `maps\fonts` (not the `.txt` tables), the whole
file is read once, `font::icons::replacements` draws the sets for that
font, and `font::patch::apply` appends them. Each set has code points of its
own, in the unused part of the icon range:

| Set | Code points |
|---|---|
| retail | U+E100 to U+E111 |
| Xbox 360 | U+E200 to U+E211 |
| PlayStation | U+E220 to U+E231 |
| keyboard and mouse | U+E240 to U+E251 |
| Apple TV remote | U+E260 to U+E271 |
| Steam Controller | U+E280 to U+E291 |
| keyboard in a menu (Back) | U+E292 |
| package pictures | U+E300 to U+E3FE |

In `auto`, `game-core/src/icons/package.rs` allocates up to 255 aliases for
uploaded pictures, in package and button order. Identical PNGs for the same
control share an alias. Built-in copies use the source's code point.
`font::icons::picture` averages RGBA coverage, fits the art to each font's
button height and stores ARGB4444. Wide pictures shrink to fit the glyph
limits. The lookup keeps U+E3FF free as a filler marker. When the enabled
packages together exceed the available slots, the game reports the excess
and shows Xbox pictures for it.

The superbounce medals take U+E2A0 to U+E2A6, and the Incel medal
([teabag.md](../../extensions/game/teabag.md)) U+E2A7, in `conduit-13` and
`conduit-12` only (`font::medals`, [hud-kit.md](../../tools/hud-kit/hud-kit.md),
"The medals"), through the same rewrite and `apply`. The HUD's direction
arrows take U+E2B0 to U+E2B7 (`font::arrows`) and the charge ring's arcs
U+E2C0 to U+E2FE (`font::ring`, [hud-kit.md](../../tools/hud-kit/hud-kit.md),
"Gauges"), in every font.

`apply` gives each new code point a new record at the end of the record
table, moves the pixel data up by the size of those records, fixes every
offset and the header's totals, and appends the new streams. The maximum
stream length and pixel total are recomputed from the final records, including
when a replacement shrinks. Splitting a shared record retains its placement.
The result passes `Font::validate`, and every retail glyph decodes as before.

An occupied built-in range disables its substitutions. An occupied package
slot disables just that picture. The check runs on the original font before
the rewrite. A shared record counts as filler only when it also matches the
missing-character record at U+FFFF and the uniform U+E300..E3FF tail.
Sharing an ordinary symbol between two code points is insufficient.
The resulting font is fully validated before it is served.

If any opened font fails to patch, substitutions are disabled. If a font
lacks a source button, that substitution is disabled across all fonts for
the rest of the run. This conservative fallback keeps prompts on their
original code points instead of showing a missing glyph or a mod's unrelated
artwork. The original code points always remain available.

`font::encode` is the compressor: runs for transparent and
opaque pixels, pair and single bytes for the eight run alphas, and a literal
word wherever the colour changes or the alpha is not a run level.

**2. The lookup picks a set.** The game keeps decoded glyphs in a cache keyed
by font and code unit (0x200 entries of 0x38 bytes behind `0x54d574`, a hash
behind `0x54d570`; lookup `0x140b20`, insert with least-recently-used eviction
`0x140b80`). Everything that measures or draws a character reaches it through
`0x1407d0` (`eax` font id, first stack argument the code unit), and one more
path, `0x1f490`, takes the code unit as its third stack argument. The runner
overrides both: if the unit is U+E100 to U+E111 and the showing set has a
picture for it, the argument is rewritten to that set's code point, and the
original function runs.

A bound stick press such as crouch expands to an animation before glyph
lookup (`0x22dcbc`, `0x22e1ed`). On keyboard and mouse, each frame uses the
same binding as U+E110 or U+E111. A package can supply its own stick click
picture for these frames. Other pads keep the animation. If a font lacks
the replacement, the original frame stays visible.

The native text path has no guest lookup to hook. Menu and HUD strings are
laid out and drawn from the fonts' records (`MenuText`,
`crates/extensions/game-render/src/hud_overlay/menu_text.rs`), so it asks
`icons::shown_unit_now` for each unit: a button's unit becomes the showing
set's before the record (advance, size) and the glyph are looked up, and the
page holds that unit's glyph. The string is checked as the game wrote it. The
keyboard keycaps and the pad's balls therefore take their own widths, and
`auto` changes them with the device in use.

Because the cache is keyed by code unit, **changing set needs no flush**. The
next string drawn asks for other code units; the old glyphs age out. So the
icons can follow the device live.

**Following the device.** The player-one pad that combines the keyboard with
the first physical controller (`KeyboardFallback`) notes fresh input in `input::active::ActiveDevice`. Bound key presses,
mouse buttons and mouse-look motion count as keyboard activity, even slow
motion below a controller's drift threshold. A new pad button press, pressure
increase or deliberate stick deflection selects the pad. Held controls,
key autorepeat, releases and small stick jitter do not steal the selection.

If both devices produce new input in one poll, keyboard input wins. A pad whose
name says Sony, DualShock, DualSense, PlayStation, PS4 or PS5 is a PlayStation
pad. The Apple TV remote and Steam Controller get their own sets by name.
Any other pad gets the 360 set.

A browser's pad name (`Gamepad.id`) may
carry only the USB vendor: Sony's `054c` is a PlayStation pad, Valve's
`28de` a Steam Controller. The browser's web runtime installs the same
icons over its own keyboard and pads ([web-runtime.md](../../apps/web-runtime/web-runtime.md),
"Input").

| `icons` | Shows |
|---|---|
| `auto` | the last-used device's set. The first poll identifies an attached pad; otherwise keyboard. Before discovery it prefers an available keyboard. Disconnecting the pad returns to keyboard. |
| `xbox` | retail; nothing is installed |
| `xbox360`, `playstation`, `keyboard`, `remote`, `steam` | that set, always |

## Halo 1 weapon glyphs

Halo 2's pickup and swap rows end in a picture of the weapon, a glyph at
U+E112..U+E12B in the conduit fonts. Halo 1's weapons have none, so
`h2 import halo1` draws one for each from the weapon's own render model, and
the `glyphs` kit adds them to every font at code units of their own.

| Piece | Where |
|---|---|
| Slots and code units | `h1_tags::weapons`: U+E700 + slot, 14 slots (assault rifle, pistol, sniper rifle, shotgun, rocket launcher, plasma pistol, plasma rifle, needler, flamethrower, fuel rod gun, energy sword, frag grenade, plasma grenade, Custom Edition's plasma cannon) |
| Drawing from a model | `weapon_glyph::draw` (the game-neutral drawer, [below](#shared-drawer)); `h1_assets::glyphs` reads a Halo 1 weapon's tag, model and markers into it |
| Grenades | `weapon_glyph::grenade` (`h1_tags::weapons::grenade`), shapes drawn in code like the button icons; no retail pixel is copied |
| The file | `<data>/h1/weapon-glyphs.h1wg` (`content::store::h1_weapon_glyphs`), written by the import, read at boot; no image is in the repository |
| Into the fonts | `KitInputs::weapon_glyphs`, then `kits::glyphs` after the gear and the marks (`workspace::kits`) |
| Into the rows | `h1_assets::text::events`: a weapon's pickup argument is its glyph's code unit when the weapon is drawable, else its authored silhouette |

**Retail's glyphs** (read from the disc, `conduit-16`): white, `x_offset` 0,
advance the width, flush to the bounding box, the top 19 pixels above the
baseline (the font's ascent), 18 to 23 pixels tall (most 22) and at most 100
wide, the barrel to the right. They use the alpha levels 0, 3, 4, 7, 8, 11,
12 and 15 of 15: fill 7, outline and creases 11, the brightest lines 15.

**Drawing a weapon** (`weapon_glyph::draw`, for every game):

1. The view comes from the model's markers, not from its longest axis. The
   barrel is the muzzle marker (`primary trigger`, else `fire`, `flare`) less
   the grip (the mean of the `hand` markers, else `ground point`), in the
   ground plane, because a hand sits below the barrel; a barrel within 32
   degrees of x or y is looked at along that axis, and the markers' sign puts
   it to the right. A barrel mostly along z (the flamethrower's) is looked at
   along the markers' own direction, tilt included. Up is model z, or the
   broader horizontal axis for a standing barrel. A weapon without
   both markers (a melee weapon) is drawn along the longest axis of its
   bounding box, the marker it has giving the sign (else positive); only a
   mesh with no extent is the error `NoBarrel`.
2. Side-on, at eight times the size, the model goes into depth, part and
   normal buffers. Depth steps (bright), part seams and normal creases (line)
   and the silhouette's inner edge (outline) are averaged to the final size
   and snapped to the retail levels; a tip that would fall under the faintest
   level is held at it, so the glyph is flush.
3. One scale for every weapon, `PX_PER_UNIT` (the assault rifle's height at
   22 pixels), so a pistol is not as tall as the sniper rifle; then clamped to
   18..=23 pixels tall and at most 100 wide, so a tall weapon is shrunk and the
   sniper rifle, which would be wider than 100, is drawn a little squeezed.

The import draws each weapon of every source it opens that the set lacks. A
level that is unchanged is opened for this only when there is no set yet. A weapon that cannot be drawn is named in the import's
output: the Custom Edition plasma cannon is stored with vertex type 4, whose
vertex entry is outside the tag memory the reader follows, so it reads as
`unsupported: cache vertex type 4` ([models.md](../../games/h1/objects/models.md))
and keeps its authored silhouette in the prompt. `h1_tags::weapons::VERSION` is the
file's version: a file of another version is drawn again.

The preview sheet (`cargo xtask test -p h1-assets --disc -E
'test(glyph_preview_sheet)'`, an ignored disc test) draws every glyph beside
retail's and builds a pickup line each way through the patched font. Its
output stays outside the repository.

### Shared drawer

The drawing and the file are one crate with no game named,
[`weapon-glyph`](../../../crates/tools/weapon-glyph/) (`crates/tools`): `draw`
(a mesh with markers into a retail-shaped glyph: `Weapon`, `orient`, `scale`,
`glyph`), `grenade` / `Grenade` (frag, plasma, spike, firebomb drawn in code),
`Glyph`, and `Set<L>` (the glyphs by slot, their file and the font patch,
`font::patch::Patcher`) for a `Layout` that a game's tags crate implements: the
file's magic and version, the first code unit and the slot count. A game's
crates own what is the game's: the slot table, the code units, and how a model
and its markers are read.

| Game | Layout and slots | Code units | File | Drawn from |
|---|---|---|---|---|
| Halo 1 | `h1_tags::weapons` (`H1`, `H1WG`), 14 | U+E700..U+E70D | `<data>/h1/weapon-glyphs.h1wg` | `h1_assets::glyphs` (a `weap` tag's model and markers) |
| Halo 3 | `h3_tags::weapons` (`H3`, `H3WG`), 26 | U+E780..U+E799 | `<data>/h3/weapon-glyphs.h3wg` | `h3_convert::glyphs` (a `weap`'s `hlmt`, its render model and markers) |

The ranges are disjoint (`weapon_glyph::ranges_are_disjoint`, tested in each
game's slots test) and clear of the retail icons (U+E000..U+E3FF), the lobby's
marks (U+E4xx), the weapon silhouettes' rows (U+E5xx) and the Firefight
skulls (U+E6xx). A new game takes the next block of U+E800 and up past its own
slot count, and adds its row here.

## Halo 3 weapon glyphs

`h2 import halo3` draws a glyph for each converted weapon and grenade the
same way, into `<data>/h3/weapon-glyphs.h3wg`; the `glyphs` kit adds it to
every font beside Halo 1's (`KitInputs::weapon_glyphs` is one set per game,
`boot` reads both files).

| Piece | Where |
|---|---|
| Slots and code units | `h3_tags::weapons`: U+E780 + slot, 26 slots, the weapons and grenades of `halo3.sandbox.yaml` by their Halo 3 tag path (22 weapons: assault rifle, SMG, battle rifle, carbine, magnum, plasma pistol, plasma rifle, needler, sniper rifle, rocket launcher, shotgun, flamethrower, energy sword, brute shot, beam rifle, fuel rod cannon, sentinel beam, mauler, spiker, gravity hammer, Spartan laser, missile pod; 4 grenades: frag, plasma, spike, firebomb) |
| Reading a weapon | `h3_convert::glyphs::weapon`: the `weap`'s `hlmt`, its render model read and wound as the conversion reads it, laid into the converted model shape (`model::to_halo1`), then `h1_assets::glyphs::from_model` (the first visible permutation of each region and the markers in model space) |
| Markers | matched with `_` and ` ` alike: `primary_trigger` is the muzzle (`primary trigger`, `fire`, `flare`), a marker with `hand` in its name the grip, else `ground point`; a model missing either (a melee weapon) is drawn along its bounding box's longest axis; only a mesh with no extent is `NoBarrel` |
| Grenades | drawn in code (`weapon_glyph::Grenade`); no model |
| Import | `h3_store_glyphs::WeaponGlyphs`: each map opened has its weapons drawn into the set when the set lacks them; a map imported already is opened again only when the glyphs were never drawn; the grenades are added and the file written when it changed. `--force` draws again |
| Into the rows | `h3_tags::weapons::prompt_argument(slot)`: the argument a pickup or swap row takes, the weapon's name and its glyph inline ("battle rifle U+E782") |

Not drawn: the red and blue powerups (orbs picked up with no prompt) and the
deployable equipment (not converted, [weapons.md](../../games/h3/weapons.md)).

**Pickup and swap rows.** A converted Halo 3 weapon carries no
`pickup_message` or `swap_message` (`h3_convert::arsenal` does not copy
them; the import stores Halo 3's string lists, [import.md](../../games/h3/import.md#strings),
but no route reads a weapon's rows from them), so there is no row yet to name
the glyph in. `prompt_argument` is the argument the rows take, and the Halo 1
sandbox's route (`h1_assets::text::multiplayer::PickupText`: an event `hmt `
attached at `scnr +0x208`, its route keys written into the item's `+0xcc..+0xdc`
fields) is the pattern: a Halo 3 equivalent needs the two templates (pick up,
swap), the routes on each converted `weap`, and the attach in the level
sandbox build. That is not built.

The disc test (ignored; needs the Halo 3 disc) draws every weapon the first
maps hold and prints each weapon's markers and how it drew:

```sh
H3_ISO=disc/halo3.iso H3_GLYPH_OUT=/tmp/h3-glyphs \
  cargo xtask test -p h3-convert --disc -E 'test(disc_every_halo_3_weapon_draws_a_glyph)'
```

`H3_GLYPH_OUT` writes `h3-weapon-glyphs.png`, one row per slot, for a look.

## Limits and open questions

- The combined player-one pad in `h2 play` tracks built-in pad kinds.
  With the keyboard off, direct physical pads still match package sets by
  name. Headless `h2 run` uses its default keyboard bindings,
  including for forced keyboard icons. Pads on ports two to four do not
  change the icons.
- A pad that reports a generic name and matches no package gets the 360
  set. Use `--icons playstation` to choose another.
- Text that the game measured before a switch is not measured again until the
  game lays it out again. Retained layouts may keep earlier advances until
  refreshed.
  Live switching on every screen has not been verified.
- The hooks add a host call to every glyph lookup. The cost was not measured;
  `icons = xbox` installs nothing.
- The hook addresses are for the 1.0 image; a title update that moves the font
  code needs them found again ([title-updates.md](../../formats/map/title-updates.md)).
- Keyboard labels are English key names. A long label is cut at 12 characters.
- The title prompt is English only. A title screen that looks its string
  up once, before the language is cached, keeps the retail text for that
  showing.
- All 32 fonts, including the Asian fonts, were patched and fully decoded
  offline; every original glyph's pixels were checked unchanged. Asian
  language screens have not been run.

## Tests

`cargo xtask test -p font -p vfs -p input -p game-core`.
The button tests use synthetic fonts and in-memory files.

- `game-core` `icons::tests::package_*` covers two device selections,
  shared tiles, copied and missing pictures, stick presses, fixed choices,
  occupied slots and a second font missing a button.
- `font::icons` tests cover transparent edges, placement in a real-sized
  cell and preservation of the filler and Xbox glyphs.

- `game` `hud_overlay::menu_text::tests::a_button_prompt_follows_the_input_in_use`:
  one string lays out the keycap on the keyboard and the pad's glyph on a
  controller.
- `game` `icons::tests`: Back shows ESC on the keyboard in a menu and V's
  cap in gameplay, a pad and the Theater page keep theirs, a font without
  room for the menu cap keeps the binding's cap, and the select word is
  A's label. `title_prompt::tests`: the prompt names the key only for the
  title's id, in the main menu, in English, on the keyboard.
- `font::icons::tests::the_menu_layers_keycaps_go_beside_the_sets`.

- `font::encode`: every byte kind, run splitting at 63, the eight run alphas,
  literals, and a pseudo-random round trip through the decoder.
- `font::patch`: in-place rewrite of an owned record, a new record for a
  shared or unmapped unit, record 0 untouched, other glyphs, metrics and
  kerning unchanged, header totals equal to the file, bad sizes rejected.
- `font::icons`: the rasteriser (coverage, symmetry, area of a disc, outline
  width, blending, pixel conversion); the label set covers every key name
  `crates/platform/input` accepts; every icon at heights 9 to 24 fits the glyph limits
  and survives the compressor; the bumper pair is white at run levels with the
  right side lit; face balls have the right colours; key caps are light with
  dark letters and follow the labels; each set's code points are distinct; a
  patched font validates and still draws the retail glyphs.
- `vfs::rewrite`: rewritten size in `stat` and listings, reads at and past the
  end, pass-through for other files, a declined file asked once.
- `input::active` and the fallback pad: fresh keyboard/pad activity, slow
  mouse motion, held controls, autorepeat, pad kind by name and drift ignored.
- `boot::icons`: labels from the default and from custom bindings; `auto`
  follows the device; a fixed set ignores it; only font files are rewritten.
  Synthetic generated handlers verify both hook argument offsets, preserve
  the high word and neighbouring arguments, and execute the original handler.

- `h1_tags::weapons`: slots and code units, grenades in retail's metrics, a set
  surviving its file, glyphs going into a font and back out unchanged.
- `weapon_glyph::draw`: the barrel to the right for models facing every way, a
  diagonal and a leaning standing barrel, markers over the longer side (and
  `primary_trigger` for `primary trigger`), one scale inside retail's range,
  interior line work. `weapon_glyph` (root): the file of two invented layouts
  and nothing of another's, two games' glyphs in one font, disjoint ranges, the
  four grenades distinct and retail-shaped.
- `h1_assets::glyphs`: a drawing refusal is the weapon's error naming it; the
  grenades fill their slots.
- `h1_assets::text`: a weapon's prompt row names its glyph's code unit and the
  patched font draws it; a weapon with no model keeps its plain row.
- `workspace::kit_tests`: the `glyphs` kit adds the weapon glyphs after the gear,
  and two games' sets side by side in either order.

## Offline previews

`h2 font` uses the same binding labels, patcher and substitution rules:

```sh
h2 font disc.iso conduit-16 '<button code points>' --icons playstation --glyph-colors --out "$TMPDIR/buttons.png"
h2 font disc.iso conduit-16 '<button code points>' --icons keyboard --bindings keys.toml --glyph-colors --out "$TMPDIR/keys.png"
```

Supply actual U+E100..E111 characters as the text. Omit `--icons` for the
original glyphs. Previewing requires a fixed set: `auto` needs live input.
`--all` validates original fonts and cannot be combined with preview options.
Output stays outside the repository, as do all visual comparisons.

## Not verified

The synthetic tests do not need disc data. The offline all-font audit and
visual comparison read the user's disc at runtime and commit no pixels.
A run is needed to show that the game's own text path reaches the hooks,
accepts the longer font files and displays the new records; CPU font renders
and synthetic dispatch tests cannot establish that integration. Not run
either: the ESC cap in a menu, the title's "PRESS SPACE TO CONTINUE"
(whether the title screen looks its string up after the language is
cached), and whether the title screen counts as a menu (`menu_up`).
