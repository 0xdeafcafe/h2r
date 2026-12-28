# Screens of ours: the UI kit

Status: Built. The kit and its static checks and offline preview are tested; the in-game checks are listed under "Not verified".
Code: `crates/extensions/game-core/src/ui_kit/`, `crates/formats/ui-raster/` (the preview's canvas and dialog blur), `crates/extensions/game-core/src/list_class.rs`. Tests: `ui_kit::screens::tests`, `ui_kit::page::tests`, `string_ids.rs`.
Switch: none (a kit screen's texts are the feature `ui-kit-texts.<name>`).

Every screen we add to Halo 2's menus is a list screen of our own class
(`crates/extensions/game-core/src/list_class.rs`, [ui.md](../../formats/tags/ui.md) "Screen and list
classes"). Each one we built by hand failed in the same few ways first. The
kit (`crates/extensions/game-core/src/ui_kit/`) is there so those mistakes can't be made
again, and so a screen can be seen and checked before anyone runs the game.

| Module | What it gives a screen |
|---|---|
| `ui_kit::ids` | String ids by family name, from one registry checked at compile time |
| `ui_kit::input` | Events read as inputs, glyphs by name, legends, the opener-press guard |
| `ui_kit::lifecycle` | Closing as B does, and work that waits until the screen is freed |
| `ui_kit::spec` | A screen as data (`ScreenSpec`, the `Describe` trait) and the static checks |
| `ui_kit::screen` | `KitScreen`: a declared screen on the list class |
| `ui_kit::screens` | The skulls, co-op and sign-in screens described, with sample states |
| `ui_kit::card`, `ui_kit::card_screen` | Cards, the card row and the carousel: a doc's `cards:` block, its offline page and its class in the game ("Cards and the card row") |
| `ui_kit::floating` | The floating menu: a doc's `floating:` block, its anchor through `canvas_fit`, its offline page ("The floating menu") |
| `ui_kit::preview` | A screen drawn offline from the disc's tags and fonts |

## Ids

String ids come from one registry, `ui_kit::ids::FAMILIES`, checked at compile time: no two families share an id, and a family whose lookup compares fewer than 32 bits says so with `mask`, so the registry checks that masked range against every other family (the co-op texts and the community variants once collided that way). A screen takes its ids by name (`ids::family("my.screen")`); "Adding a screen" has the steps.

## Input

`ui_kit::input::Input::from_event` is the one place an event is read. The screen's event slot (screen slot 10) is handed an event whose kind word (`+0`) is a direction or a button: the controller update raises kind 1 up, 2 left, 3 down and 4 right (d-pad or left stick), first when pushed and then every 250 ms while held. Buttons are kind 5 with the button in `+8` (A 0, B 1, X 2, Y 3, Start 12, Back 13), raised only on the frame the button goes down. Directions never arrive as buttons 8 to 11.

- **The opener's press.** The press that opens a screen can be seen again by it. `input::OpenerGuard` drops a confirm that comes within 50 ms of opening (`input::OPENER_GUARD`).
- **A press held from before.** A screen that opens over gameplay on its own (the VR headset dialog) arms `input::HeldLatch` with the pads at its opening (`input::pads`, fed by `pointer_tap` at each guest pad read) and drops, in its event hook, any input held then until it has been released and pressed again.
- **The closing press.** A closing screen keeps its window until it is freed, and the dispatcher gives the first window holding a screen every press. A press on a closing screen of ours goes to the screen beneath it (`lifecycle::while_closing`), except one within 50 ms of the close starting (`lifecycle::CLOSE_GUARD`), which is the closing press seen again and is dropped. The lobby takes input as soon as a dialog of ours starts closing (docs/extensions/game/ui-builder.md "Behaviour").
- **Glyphs.** Prompts are `Glyph`s, not raw code points (U+E100 A, U+E101 B, U+E102 X, U+E103 Y, U+E108 to U+E10B the d-pad, U+E10C Start, U+E10D Back). `input::footer_legend` lays them out as retail's footers do (below).

## Lifecycle

`ui_kit::lifecycle` opens a screen with `0x149f1e(player mask, loader)` and closes one with `0x14800c` (EAX the screen's slot `+0x78`, ECX its window `+0x74`), as the generic back handler closes on B. The close starts the out transition; the stack frees the screen when that ends, calling the destructor (screen slot 0) first. A screen of ours comes in within 333 ms and goes out within 200 ms (`lifecycle::cap_transition`, `animation::OPEN_TICKS` and `CLOSE_TICKS`; docs/extensions/game/ui-builder.md "Transitions").

The list class discards the closing timer and its description, picture and panel
widget references when the instance is destroyed. During a close it forwards
a later input only along the active screen's focus path for that controller.
A pending replacement or stale focused widget consumes the input.

Anything that must run on the screen underneath (a retail press, a level start) waits for the destructor: `lifecycle::AfterClose`, which `Then::CloseThen` uses for every kit screen. Running it while the page is still closing lets the closing page's teardown undo it (the skulls page's difficulty press stored the difficulty and the teardown reset it, so Start seemed stuck).

## Back navigation

The generic B and Back event handler closes by window and slot. In the
game-shell channel (window 5), opening a screen can save the old screen's
reopen request and its focus. Back pops one saved request. The lobby
dialog channel (window 3) has one active screen and one pending screen.
When the pending screen takes over, the channel sends the old screen a
close message and frees it after the out transition.

`ui_back::RetailBack` remembers Game Setup only when an eligible selector
replaces the active Game Setup in the same lobby channel. B or Back
queues Game Setup with a return request, so the window initialises the
replacement and sends the outgoing selector its normal Back message.
The supported selectors are **Change Map**, **Change Game Type**, the
lobby's **Select Level** and **Difficulty**, and kit pages loaded directly from
Game Setup, including Firefight and scripted Quick Options. A return to
Game Setup focuses the opening action in the rebuilt list. The feature uses
the selector's normal confirmation path for A. A variant list opened
from Change Game Type remembers the category row and its Game Setup return.
Back rebuilds the category list and restores focus using the new list's
datum handle. The channel free hook drops each outgoing instance's return. Profile and sign-in
flows, variant editors, controller settings, and other dialogs with
their own commit or navigation paths use retail behaviour. The game-shell
channel uses its own reopen history.

The value picker releases its offered values and setter when its screen is
freed. An outgoing picker can finish closing after another row has offered
a new picker without clearing the new values.

An empty custom variant list gives its screen focus when its channel has no
focused widget. B and Back reach the screen even when there is no row.

The Xbox Live menu's screen-tag lookup serves a private copy of the
screen header and panes. Other screens resolving the same tag see the
map's original list and text blocks. Forwarded Live row presses pass a
private retail row index and preserve the selected display row. Building
the Live or main menu clears pending lobby mode requests and playlist scope.

The [map picker](map-select.md) also restores the folder list when Back
dismisses a category's maps, independent of the lobby Back switch. A list
opened directly from Game Setup returns there. The list records its opener
when built, including when the same map category is reachable both ways. Use
[`ui.stack`](../agent/agent-api-host.md#ui-what-the-menus-show) to inspect
the active screen, its Back target, and map picker focus. The lobby Back
switch is listed in [Switches](../../runtime/switches.md#settings).

## Describe

A screen is data a check can read. `ui_kit::spec::ScreenSpec` says what a screen shows and what each row does, and the `Describe` trait (`fn spec(&self) -> ScreenSpec`) is what an existing screen that keeps its own `Rows` implements to get the checks and the preview. The static checks, offline preview and open-screen log line read the same spec.

## Adding a screen

1. **Ids.** Add a family to `ui_kit::ids::FAMILIES`, with a free range and a
   name. The build fails if it overlaps another family, or if a family whose
   lookup compares fewer than 32 bits (`mask`) would claim one of its ids.
   Take the ids with `const IDS: Family = ids::family("my.screen");`. A
   `KitScreen` needs `2 + 3 × rows` slots (the title, a label, a value and
   a description per row, then the footer legend); `KitScreen::class` panics
   at install if the family is too small.
2. **Declare it.** Its presentation is its doc,
   `content/ui/screens/<name>.yaml` ([ui-builder.md](ui-builder.md)
   "Screens in YAML"): the title, the legend, the kind and layout (the
   Controls list, the level select's, or a dialog on Quick Options or the
   large dialog over a named opener), the description block, whether it
   scrolls, and the fixed rows' labels and descriptions.
   `KitScreen::new(feature, name, ids)` reads it, and panics with the
   doc's named error when the screen has none; the tests load every doc
   first. Write a new screen's doc before its Rust (copy a like screen's:
   `kit.example.yaml` for a list, `kit.dialog.yaml` for a settings
   dialog); the converter builds the screen to write it, so it can't make
   the first one. The Rust is the rows and what they do:

   ```rust
   const IDS: Family = ids::family("kit.example");
   let screen = KitScreen::new("kit-example", "kit.example", IDS)
       .row(Row::value("Grunts", &["On", "Off"], get, set).describe("Grunts' heads pop."))
       .row(Row::info("Status", || "Ready".into()))
       .row(Row::text("Name", 15, get_name, |t| format!("typed {t:?}")))
       .row(Row::action("Start", || Then::close_then(start_level)).describe("Start the level."));
   let screen = Arc::new(screen);
   registry.add(&KitTexts(Arc::clone(&screen)))?; // its texts, as a locale source (feature ui-kit-texts.<name>)
   registry.add(&screen.class())?;                 // the list class
   ```

   Row kinds: `Row::action` (A runs it; it returns `Then::Stay(log)`,
   `Then::Open(screen)`, `Then::Close` or `Then::CloseThen(work)`),
   `Row::value` (left and right step through the values and wrap; A opens
   the value picker on them, retail's `low_level_settings`, see
   [ui-builder.md](ui-builder.md) "The value picker"; a toggle is two values), `Row::info` (read-only), and `Row::text`
   (A opens the game's keyboard; the typed text comes back once the keyboard
   closes). A doc row (`row.N`) gives the row in that place its label, and
   its description when it has one. `layout: level_select` moves the list
   onto the level select's one-text skin and puts values in the label
   (`Mythic: On`), as the skulls page does. A `description` widget adds
   the focused row's description in its block. Use `.live_help(get_text)`
   for a line in that block shared by all rows, such as the Clanker
   profile; `.description_animation(track)` gives the block a widget
   animation of its own. It redraws when the text changes even if focus
   stays on the same row.
   `kind: dialog`, `layout: large`, `backing: over` and an `opener`
   (`DialogBase::Large`, the one the game maps have) make the screen a
   dialog of its rows over whatever opened it; see
   [ui-builder.md](ui-builder.md) "The Dialog kind". The legend's
   prompts go in the footer (below). `scrolls: true` says more rows than
   the list shows is meant.

   **A settings page** is `layout: settings` and a `settings:` block: a
   YAML file and a one-line `page` ([ui-builder.md](ui-builder.md) "The
   settings dialog"). The doc gives the header (icon, name, and what the
   window is for, or the Game Setup row that opens it), each row's label,
   help and picker text, and the setting or binding behind it; the kit
   lays it out as Quick Options, derives the legend, and shows the
   focused row's help under the rows:

   ```yaml
   # content/ui/screens/bots.yaml
   screen: bots
   kind: dialog
   layout: settings
   backing: over
   opener: game-setup.clankers
   settings:
     host: menu
     icon: spartan
     name: "Bots in this game"
     about: "Add bots to this game."
   widgets:
     title:
       component: title
       text: "BOTS"
   rows:
     row.0:
       kind: value
       text: "Count"
       help: "How many bots join."
       setting: bots.count
       explain: "How many bots join this game, from 1 to 15."
   ```

   ```rust
   pub fn page(store: Arc<Store>) -> KitScreen {
       settings::screen("bots", "bots", ids::family("bots"), Some(store), Bindings::new())
           .unwrap_or_else(|e| panic!("{e}"))
   }
   ```

   A row whose behaviour is the feature's (`bind: bots.reset`) takes one
   closure registered by name (`Bindings::new().action("bots.reset",
   || Then::Stay(...))`).

   **Choice rows.** A `setting:` row's choices come from the setting's
   `Def` through `ui_kit::choice` (a `Kind::Choice`'s labels, a
   `Kind::Int`'s steps or else every number of its range, Off and On for
   a `Kind::Bool`); `values:` in the doc names them. Left and right step
   and wrap, A opens the value picker, and each change is saved in the
   store at once, so its change callbacks see it. Outside a settings
   doc, `ChoiceRow::row(store)` gives the same value row in Rust.

   The kit's own example is `kit.choices` (`h2 ui preview kit.choices`,
   over example settings no profile holds); its table test is
   `ui_kit::page::tests::kit_choices_page`.
3. **Open it** from an `Open(name)` row on another screen of ours, or with
   `list_class::open(cx, chain, name)` (`0x149f1e(player mask, loader)`).
   `0x149f1e` always opens on window 5. A screen opened from inside a
   lobby dialog (window 3) has to open on the pressing screen's own
   window and slot instead, or it ends up under the lobby. For that, a
   `Rows::press` returns `Chosen::Push(name)` (`list_class::push`), with a
   request built the way the Halo 1 Options row builds its own.
4. **Check it.** Add the screen to `ui_kit::screens::NAMES` and `sample`,
   and to `ui_kit::data::FROM_DOC`. The
   tests then check it without the disc, and against the disc when it's
   there (below).
5. **Preview it.**
   `h2 ui preview <screen> [--state NAME|all] [--focus N] [--press up,a,...] [--disc disc.iso] [--out DIR]`
   prints the log line and every check, then draws each state as a PNG
   with a JSON of its widget rects beside it; `h2 ui sheet` draws every
   screen in every state on one page ([ui-builder.md](ui-builder.md)). The test
   `game::core_whole_game_tests::ui_kit_screens::preview_and_check_against_the_disc` with
   `H2_UI_PREVIEW_DIR=<dir>` draws every screen at its first and last row.
   Previews go to a scratch or keep directory, never into git (they come from
   the disc).
6. **Then the game run** (the user does it): go through the in-game checklist
   below.

An existing screen that keeps its own `Rows` gets the checks and previews by
implementing `ui_kit::spec::Describe` (see `ui_kit/screens.rs` for the skulls
and co-op ones, and `signin_screen::spec_for`).

## Links

Where a button goes is in a file, not in Rust. A row, a card or a floating
action that the file has names its screen by `open:`. A button that Rust
presses is an entry of the file's `links:`, before `widgets:`:

```yaml
links:
  new: { text: "New Campaign", open: campaigns }
  coop:
    text: "Co-op Campaign"
    when:
      guest: coop.join
    open: coop
```

| Key | What it is |
|---|---|
| `text` | What the button says, for Studio's map |
| `press` | The button of the pad, when it is not A |
| `when` | Conditions Rust answers, each with its screen. The first that holds wins |
| `open` | The screen it opens |

A button on a screen with no file (one of the game's, Forge's place in a level,
a page Rust draws) is in `content/ui/links.yaml`, under the screen it is on:
`game:186`, `place:forge`, `pause-game-setup`. Those are buttons of ours. A few
of the game's own go elsewhere by a package's file
([ui-game-buttons.md](ui-game-buttons.md)).

Rust names the button once and asks it where to go
(`crates/extensions/game-core/src/ui_kit/links.rs`):

```rust
pub const COOP_LINK: Link = Link::new("game:186", "coop").when(&[GUEST]);
COOP_LINK.to_when(guest.then_some(GUEST))
```

A decision stays in Rust as a condition the file lists. A test holds the two
lists equal, and another every link of Rust against the files.

A link goes only where the game can open the screen
(`data::links::takes`, tables `MENUS`, `PAUSE` and `FORGE`). Some screens show
what the press before them made ready: `mods.detail` needs the map that was
chosen. The table names the links that do it, and any other is an error that
says what the screen needs. A new screen goes in its table.

These stay with Rust: a setting's list of values, a question, the keyboard, a
page of the thing a row stands for (a round, a film, a variant), and what comes
with no press.

## Cards and the card row

A card is a framed tile. A card row lays cards side by side; a carousel is
the row with one slot. A screen gets one from its doc's `cards:` block, with
no Rust of its own (`ui_kit::card`).

```
 row (kit.cards)                              carousel (firefight.wavesets)
 CARDS                                        WAVE SET
 +==============++--------------+                    +==============+
 |   map art    ||   map art    |             --+    |              |    +--
 |   220x207    ||   220x207    |               |    |   map art    |    |
 | LOCKOUT      || Ascension    |               |    |   220x207    |    |
 | 2 to 8 ...   || 2 to 8 ...   |             --+    |  [ Holdout ] |    +--
 +==============++--------------+                    | 3 rounds, .. |
 help of the focused card  1 of 6                    +==============+
 (<>) CHANGE  (A) SELECT  (B) BACK            help of the card         3 of 7

 grid (layout.cards.grid)
 +============++------------++------------+
 | LOCKOUT    || Ascension  || Beaver ... |
 | 2 to 8 ... || 2 to 8 ... || 2 to 8 ... |
 +============++------------++------------+   three across, four down
```

| Part | Row (`row`) | Grid (`grid`) | Carousel (`carousel`) |
|---|---|---|---|
| Card | 232 by 263, well 220 by 207 (a map picture's size), 12 apart | 168 by 56, no well, 8 apart | 232 by 280, well as the row's, 12 apart |
| Shown whole | 2 | 12, and it takes no more | 1, centred |
| Art | `level:` the map's picture; blueprint lines without one | none | as the row |
| Name | a text in the card, white with the focus | the same | the screen's one list row, so the game's list has the focus and the press |
| Stats, help, count | one line in the card; help and `N of M` under the cards, level with their sides | the same | the same |
| Focus | bright frame, two units thick | the same | the centred card |

| Press | Does (`card::Row::press`) |
|---|---|
| Left, Right | focus moves a card; stops at the ends |
| Up, Down | the same as left and right; in a grid, a row of three |
| past the last slot | the row slides one card: 6 UI ticks, eased out (`card::ease_out`) |
| A | opens the focused card: its `open:` screen, the row's, or the feature's pick |
| B, Back | closes |

Cards past either end peek in, cut at the row's window (`card::CLIP`, x
-304 to 304); only a card wholly inside the title-safe area shows its texts
and picture. Placement is canvas units through the screen's own `canvas_fit`
fit, as every list screen's.

A screen on the `cards` view names the layout in its options (`show: grid`)
and leaves `layout` out ([ui-views.md](ui-views.md)).

```yaml
cards:
  layout: carousel          # row | grid | carousel
  bind: firefight.wavesets  # the feature's cards (card::bound); else items
  open: some.screen         # A's screen when a card names none
  items:
    card.0: { name: "Endless", stats: "Endless, 15 waves, 7 lives", level: beavercreek, help: "..." }
states:
  sliding: { focus: 1, slide: 50 }   # 50% through the slide to card 1
```

| Screen | Cards | Opened by |
|---|---|---|
| `kit.cards` | six sample cards on a row | the preview only |
| `firefight.wavesets` | the lobby map's wave sets (`firefight_options::wave_cards`): name, map picture, `3 rounds, 15 waves, 12 lives`, help | A on the Firefight page's Wave set row (`open: firefight.wavesets` on the value row; left and right still step it) |
| `siege.variants` | the map and its map variants | the preview only |

**In the game** (`card_screen::screen`, `card_screen::class`) every layout is
a carousel, made of
retail widgets: the name is a default-skin list row under the well, the
picture is the pregame lobby's map picture moved into the well and pointed
at the focused card's map (`Rows::picture`), and stats, count and help are
text blocks. Left and right move the list's focus (`Rows::sideways_focus`).
The frames, the peeking cards and the eased slide are the offline page's
(`card::CardsPage`): no tag has a solid fill, so the game does not draw
them. `ui.stack` reports the screen in `kit.cards`.

## The floating menu

A small list over the 3D view with nothing behind it, at a point of the
screen or of the world. A screen gets one from its doc's `floating:` block
(`ui_kit::floating`).

```
            . object                    . object near the right edge
            +-----------+     +-----------+
            | Edit      |     | Edit      |   kept inside the safe area:
            | Duplicate |     | Duplicate |   `clamped` in ui.stack
            | Delete    |     | Delete    |
            | Properties|     | Properties|
            +-----------+     +-----------+
                         (A) SELECT  (B) BACK
```

| Anchor | The point |
|---|---|
| `world` | a world point through the camera each frame (`floating::project`), then the window point as the canvas point drawn there (`floating::window_point`, the inverse of `canvas_fit::window_fit`) |
| `centre`, `top`, `bottom-left` ... | `canvas_fit::Anchor` held by `canvas_fit::anchor_fit`: an edge on the safe area's edge, or the window's with `pinned: true` |

The list is the default skin with no frame art, up to six actions
(`floating::MAX_ACTIONS`), its corner at the point plus `offset`, moved to
stay inside `floating::ROOM`. Up and down move the focus, A acts (`act:`, a
name the feature gives meaning) or opens (`open:`, a screen), B closes.

```yaml
backing: none
floating:
  anchor: world        # or centre, top, bottom-left ... (+ pinned: true)
  offset: [12, 0]
  actions:
    action.0: { text: "Edit", open: forge.coordinates }
    action.1: { text: "Duplicate", act: duplicate }
states:
  right-edge: { focus: 0, point: [250, 40] }   # a world anchor's point
```

**Forge's object actions** (`forge.object-actions`,
`forge_screens::object_menu`): X on the aimed or held thing opens Edit
(Coordinates), Duplicate, Delete and Properties at the object.

| Step | Where |
|---|---|
| The object's window point, each tick | `forge_glue::editing` (`Editor::menu_point`): the monitor camera, the guest's lens |
| The list placed as the screen opens | `object_menu::place`, `list_class::move_list` (the anchor written on the served tag) |
| The drawn list moved each UI update | `object_menu::follow`, `list_class::offset_list` (the widgets' animated offset, after the game's update) |
| `ui.stack` | `kit.floating`: `point`, `list`, `clamped`, `actions` |

## The checklist

Before a game run (all of these are tests):

- [ ] **Ids**: the family is in `ids::FAMILIES` and the build passes. Every
      id the screen shows is in a family (`Finding::Id`). `string_ids.rs`
      also checks each family's real lookup function against every other
      family's ids.
- [ ] **Rows versus slots**: a list built on the Controls tag shows 5 rows
      (`preview::SHOWN`, seen in game; the tag says 6, see "Open"). More
      rows than that needs `scrolls` (`Finding::Rows`).
- [ ] **Widths**: every label and every value a row can show (not just the
      current one) fits its skin text: 245 units for the Controls skin's label
      and value columns in conduit-13, 190 for skin 0's single text in
      conduit-12 (`Finding::Wide`).
- [ ] **Description**: the focused row's description fits the description
      rectangle at the font's line height (`Finding::Description`).
- [ ] **Footer**: the legend fits the header layout's second rectangle in
      the header font (`Finding::Footer`).
- [ ] **Settings**: a page of settings is a `settings:` doc, or is in
      `ui_kit::settings::NOT_SHARED` with why; its header is the same at
      every focus and its help under the rows is the focused row's
      (`settings::tests`, the consistency rule `settings`).
- [ ] **Glyphs**: every character is drawn by the font. The icon range's
      filler record counts as missing (`Finding::Glyph`).
- [ ] **Presses**: an action row does something, a value row has at least two
      values and the screen takes left and right, and a text row opens the
      keyboard (`Finding::Press`).
- [ ] **Lifecycle**: anything that must happen on the screen underneath runs
      from `Then::CloseThen`, never straight after `close`.
- [ ] **Preview**: look at the PNG. Red outlines mark overflowing texts; a red
      bar under the list marks rows past the visible ones with no scroll
      intent.

In game, in stderr, in this order:

1. `ui: opening <name>` (from an `Open` row), or the opener's own line.
2. `<feature>: opened with N rows (our list class)`. N must be the row
   count; fewer means the loader didn't size the array.
3. `<feature>: <name>: "<Title>"; rows: [0] "Label" = "value" ...; focus 0; prompts [A] ...`.
   This is `ScreenSpec::log_line`, the same text the checks and the preview
   saw (kit screens). The co-op screens log their own `title ...; rows:` line.
4. `<feature>: row text`, once: the list drew.
5. Left or right on a value row: `<name>: right on row R: <set's line>`.
6. A on an action row that closes: `<name>: closing`, or
   `<name>: closing; the rest runs once 0x... is freed`, then
   `<name>: 0x... is freed; running what waited`. B logs
   `<name>: 0x... is freed (B)`.
7. A within 50 ms of opening:
   `<name>: a confirm N ms after opening: the press that opened it; ignored`.
8. A text row: `<name>: opening the keyboard for row R (N characters)`, then
   the row's `typed` line once the keyboard closes.

Look at the screen itself for: the title in the header, every row's text
whole, the focus moving over every row including past the visible ones, the
description updating with the focus, the legend's glyphs drawn as buttons, B
going back to the screen underneath, and nothing left on screen after it
closes.

The Mods browser and pack use the level-select bracket, list and picture.
A star marks a new map, a tick marks an installed map, and a down arrow
shows download progress. A failure says `Failed` on the row. A cold list
opens with one waiting row. Its class reserves forty slots through
`Rows::growing_capacity` and adds the returned rows without changing the
focused handle. Later catalogue updates wait for the next visit. A pack
has room for Download All and all forty maps. The action count includes
only maps eligible to start or retry. The browser uses the base map's
bitmap or the neutral lobby picture. Change Map and the lobby use the
selected slot's art. [Map selection](map-select.md)

The detail page uses the pregame lobby's action row, status panel, picture
and table. Facts and changes are `ScreenSpec::texts` over
`ScreenSpec::panel`. Each fact has separate label and value rectangles.
The action row retains focus while the download progresses or removal
awaits confirmation. The Mods classes return a `Rows::focused_footer`
slot when focus or download state changes. The list class sets it on the
footer widget when it sets the description. The preview reads the same
commands from the focused `RowSpec::prompts`.

The skulls page logs `skulls page: ...` lines ([skulls.md](skulls.md) "What it
logs"); the sign-in prompt logs `signin prompt: ...` lines ([live.md](../../live/live.md)).

## Pointer

Forge uses the panel's visible row bounds for hit testing
(`forge_view::Panel::hit`). The pointer follows the absolute row index
as the list scrolls, since the game can reuse a widget for another row.
Hover and click use the same focus and selection handlers as the pad.

A mouse or a VR hand drives the retail menus through the pad. The pointer
tap (`crates/extensions/game-core/src/pointer_tap.rs`) sits on controller 0's
`XInputGetState` and hit-tests the guest's widget tree. It sets digital
d-pad bits and writes A and B to the pad's pressure array. It reads the pointer
(`input::pointer`: a frame position, a moved flag, button edges, wheel
notches) and publishes `menu_up`, true while a screen takes the pad.

On Quest the [VR menu panel](vr-menu-panel.md) takes a single controller.
A stationary hand acquires a new target as soon as it appears. Small
movements inside that target leave a focus walk alone. Stick navigation
suspends pointing. A press retains its own point until the pad reads it.
The Quest draws the species and pressed variants of the centred dot in
both eyes. The display renderer omits its arrow while the panel owns input.

```
pointer -> hit(frame pos) -> widget under it
             focus == widget? -- no -> d-pad step, release, re-read
                               \- yes -> (click) A held
```

| Input | Pad |
|---|---|
| Mouse movement or a new hand target | d-pad steps until the focus is the widget: up or down between rows of one list, the larger axis between the rest. One step is a press and a release, so a step is one `0x24c1c5` focus step. The focus is left alone while the pointer rests. |
| Primary press | Walk to the hovered widget, allowing 500 ms per step, then hold A for two reads. A screen change ends the pulse immediately. |
| Secondary press | B. |
| Wheel notch | One up or down step; the hover walk stops until the pointer moves. |

A walk ends when a step leaves the focus where it was (a list's edge, a
widget the d-pad cannot reach) or after 48 steps. A new screen drops it.

`hit` picks the last enabled candidate covering the point on the settled
receiver. The shared modal windows 0 to 3, including the keyboard, take
priority over a personal menu. The `ui.audit` token still requires one
unambiguous receiver. A pending screen or transition blocks dispatch.
An occupied channel keeps Pause on the panel through a transition.

| Candidate | Rule |
|---|---|
| Row | Type 2, enabled, `+0x70` bound, child of a type 1 list; `row` is the datum index. |
| Button | Type 3, enabled; `row` is `+0xf8`. |
| Tab strip | Type 5; only its selected child (`+0x70`) is searched. |

The main menu and Xbox Live move the labels independently of the row
containers (`custom_games::repitch`). The first enabled text child with
area supplies the hit rectangle on those lists and for empty containers.
The list and bound datum index identify the row even if it changes widget.

A rectangle is the widget header (`+0x20`, moved by the animated offset at
`+0x58`) in canvas units, read by `scene_extract::ui::widget_rect`. The
pointer's frame position becomes a canvas point by scaling to 640x480 and
undoing the window's uniform fit (`canvas_fit::unmap_point`, the inverse of
`map_point`), so a pillarboxed frame hits what it draws.

Not done: a tab header, and the left and right of a value row, are not
clicked. The pointer lands on them and logs a gap once per screen id; the
pad still works.

**Cursor art** (`content/ui/art/`, original, the SVG sources in `src/`;
the Covenant fin has PNGs only). The pointer follows the active player's
character; human is the default.

| Character | Pointer | Pressed | VR dot |
|---|---|---|---|
| Spartan, default | `cursor-human.png` (arrow, stencil slots, ice-blue tail) | `cursor-human-pressed.png` | `cursor-dot-human.png` |
| Elite | `cursor-covenant.png` (swept violet fin) | `cursor-covenant-pressed.png` | `cursor-dot-covenant.png` |

Every image is 128 px. The pointers' hot spot is (8, 8) in both
characters, so a switch never moves the click point; the dots' is
(64, 64).

### The cursor

[Studio cursor sets](../../apps/studio/design/controls.md) override the
built-in pictures per character. The last enabled assignment wins.
`game-core/src/pointer_cursor/package.rs` fits Rest and Pressed into the
existing 128 px source, aligning the authored hot spot with (8, 8). The
renderer caches the four variants on first use. Relaunch after changing
art. A private game capture omits the desktop pointer, so check it in the
game window. The [headset](vr-menu-panel.md) receives a centred pair.

On desktop, while `menu_up` is true and the active pointer has a position, the display
renderer draws one cursor quad over the frame's last view
(`native_render::cursor`, appended after the frame's ops in
`Renderer::draw`). It goes through the overlay stage's `OverlayGpu` as a
movie frame whose texels are the art, so no program of its own exists. The
position is read at draw time. Only the display's renderer has a cursor
source (`render_glue::install_game`), so a private capture carries none.

| | |
|---|---|
| Size | 32 px on the 640x480 canvas, scaled by `min(w / 640, h / 480)` of the target |
| Hot spot | (8, 8) of the 128 px source, on the pointer |
| Default art | `content/ui/art/cursor-{human,covenant}[-pressed].png`; pressed while the primary button is held |
| Species | The model byte of controller 0's profile appearance block (`live_telemetry::layout::APPEARANCE_MODEL`, read by `pointer_cursor::note_species` at each pad read): Elite (1) takes covenant, anything else human |

A missing or unreadable file is one `logging::gap!` and the cursor draws
nothing for that variant; the OS cursor is hidden while a menu is up. A
variant is loaded once per process.

## Rules and limits

- **Continue on A over the focused row only.** A selects the focused row, B goes back, and the class takes no extra buttons (`ListClass::action_buttons(&[])`). Sandbox opens Review Mission with Play focused. Only A on Play starts the level.
- **Give a widget of ours the animation of the retail screen it copies.** A text or bitmap block with animation 0 has no transition: it stays fully drawn through its screen's out transition (`TextBlock::animation`, `PictureSpec::animation`).
- **Our screens are built on the Controls tag, whose list lays out 6 rows (5 seen).** A layout that wants the page's height sets `ListLayout::visible`; the rows past the Controls handler's six item widgets come from item widgets of ours (`list_class::extra_items`).
- **Run a level start from the press with our screen up when the press itself pushes the next screen** (the difficulty's loading screen). Running a retail press from the destructor of a closed screen of ours makes the player watch the screen underneath come back first, and races the stack when the close comes early. Otherwise run it after the close (Lifecycle).
- **Family ids are never hand-picked.** The registry fails the build on an overlap, including a masked family's range (Ids).
- **Read an event only through `Input::from_event`** (Input).
- **The footer holds the legend; the description holds the description.** Retail never puts a legend under the description: every game shell screen has a footer text widget (`screen +0x338`, made with the header at `0x22ff53`, in the `wigl` header layout's second rectangle, filled from the tag's `panes[0] +2` string by `0x2300cf`), and retail's footer strings read `<glyph> SELECT  <glyph> BACK` (glyph, space, capitals; two spaces between prompts). Kit screens and the skulls page set the footer (`ListClass::footer`, `list_class::setup_pane_footer`), and the skulls page's footer is checked against `input::footer_legend` glyph for glyph.
- **Check row count, text width, where the description sits and which glyphs draw before a game run.** The checks and the preview cover all of that; what is on top of what they do not.

## The preview

`preview::Disc::render` draws a screen the way the game shell does, from
`mainmenu.map` and the disc fonts:

- the `game_shell_background` screen's bitmaps (the header and footer
  bands of `framing_center`, the track lines), then the Controls tag's
  frame art (left of the cut for a moved list), lowest render depth first,
  each at its image's size with its top-left at the block's point;
- the header text and the footer legend in the `wigl` header layout's two
  rectangles, header font and colour;
- each item: the skin's bitmaps, then its texts with their justification
  (`tags::ui::justification`: 0 left, 1 right, 2 centred), focused bright,
  others at 55%; the frame (flag bit 0) on every row, lit on the focused
  one; text with a drop shadow, button glyphs in the font's own colours.

`Disc::open` reads a disc image. `Disc::open_from` takes the maps and the fonts
from any `preview::Files`, and `Disc::with_lacks` keeps nothing that was read
while its bytes were on their way: the browser's Studio opens a disc so
([web-editor.md](../../apps/studio-web/web-editor.md#ui-screens)).

`Disc::replace_package_art` overlays the UI package's PNGs at the bitmap
indices assigned by `ui_art::ALL`. For example, `mp_games2` has eleven
retail images and the package's first icon is image 11. An unsaved
`Disc::set_image` edit takes precedence until cleared. Refreshing the
package drops cached images for missing files and keeps unsaved edits.

### Font ids

A text block's font index (`+0xa`, read at `0x2537d7`) becomes the
widget's font id. For a pane caption with flag bit 3, `Disc::block_face`
uses font 1, no shadow and the shared scale at `wigl +0x4c`
([`0x253765`, `0x22d04c`](../../engine/native-render/ui/native-menus-overlay.md)).
The widget carries that scale as `caption_scale`. Wrapping, the baseline
test, drawing and overflow checks apply it to font metrics. The rectangle
stays in UI units. The Settings sample in
`content/ui/retail-samples/settings.yaml` draws its two row labels from
the screen's string table and focuses the row for the active pane.

Every text measure and draw
maps an id through the 11-entry table at `0x4e28f4` (`0x1407d8`,
`0x122540`) to a slot (`0x1224c0`, under 10, stride `0x1d0` from
`0x4e2920`), and the font init (`0x121fc0`) fills those slots line by line
from `font_table.txt`. So id N is line N: 1 conduit-12, 2 the header font,
4 conduit-13. The widget's draw call itself was followed only as far as that
table.

### Item spacing

An item's height is its bounding box over its texts and
its bitmaps without flag bit 0 (`0x2bafa4`). Inside an item a bitmap covers
its point's `y` up to `y` plus its height (Y up): the Controls skin's row
bar (508 by 26 at 0,0) then gives 26, the spacing in the game's screenshot.
Taking the point as the bitmap's top (as screen-level bitmaps are) would
give 49 for the Controls skin, which the screenshot rules out. Skin 0
(the skulls page) gives 22 by the same rule.

### Differences from the game

Drawn beside a 640 by 480 frame of the game, the co-op screen focused on row 4 lines up in rows, bars, frame and header. What differs (not verified further):

- the game fills above and below `framing_center` with dark blue (we leave it black), and the track lines scroll;
- unfocused rows' dimming is a guess (55%);
- the D-pad left and right glyphs are drawn from the header font as the font has them (a white diamond each);
- the skulls page's picture is not drawn, and its scroll arrows are drawn at the default skin's places ([ui-builder.md](ui-builder.md) "Scroll arrows"), as the game draws them.

## Not verified

- 5 or 6 Controls rows. `0x24bc12` lays out up to the list block's
  visible count, which the Controls tag gives as 6, and the Controls handler
  embeds 6 items. Yet in game our co-op screen (6 rows on the Controls tag)
  shows 5. The Xbox Live menu (a retail list, not ours) has one child item
  widget per row, six with the co-op row, laid out in its own tag's room
  ([live-custom-games.md](../../live/live-custom-games.md) §5). The checks use the 5 seen; what
  takes one away is not found.
- In a game run: our list slot 19 (`list_class::item_count`) linking the
  laid-out rows only ([ui-builder.md](ui-builder.md) "Item count"),
  read from the code and held by tests, not seen.
- Whether the footer widget keeps our legend, or the screen's tag string
  (`0x2300cf`) overwrites it after the pane is set up.
- Whether an overlong description clips or runs past its rectangle.
- Whether a screen opened from inside another call draws on top.
- The kit's keyboard row: it opens the game keyboard for controller 0 with
  context 20 (no check on Done). The sign-in prompt's keyboard path is the
  proven one.

- Cards in the game: the carousel's list row, picture, stats and count
  are read from the code and held by tests, not seen. Its scroll arrows
  are the default skin's, beside the one row. It is pushed from the
  Firefight page, a dialog; that it draws above the dialog is not seen.
- The floating menu in the game: the anchor written on the served tag at
  open, and the per-update offset (whether the game keeps an offset
  written after its update, and whether the native UI pass moves an
  item's children by their own offsets). The lens is the guest's
  horizontal field of view word (`0x00485640`) taken at 4:3 with the
  height kept on a wider window; the monitor's own lens is not read.
  Properties opens above the menu, whose rows stay drawn beneath it.

## Related

[ui-builder.md](ui-builder.md), [ui.md](../../formats/tags/ui.md), [skulls.md](skulls.md), [map-select.md](map-select.md).
