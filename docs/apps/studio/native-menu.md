# The menus

Status: Built (written without a macOS build or run; check it in the window).
Code: `crates/apps/studio/src/ui/native_menu.rs` (the menus as data, the Studio side), `src/ui/native_menu/appkit.rs` (the NSMenu), `src/ui/menu_commands.rs`, `src/app/commands/catalogue.rs`, `src/app/commands/menu_bar.rs`. Tests: `src/ui/native_menu.rs`.
Switch: none.

The window draws its menus in a row under its title on every host
(`Studio::menu_row`, `kit::menu::bar`). On macOS the system's menu bar has
them too. Its app menu is named for ick (the binary is `h2studio`, launched
with `h2 studio`), from `brand::PRODUCT`.

**View > Theme** marks the choice shared with [Settings](notices.md#settings).
The window requests that appearance for its title bar. The macOS application
sets the same appearance for native menus and clears the override for
**As the computer is set**.

## One command list

`native_menu::menus` builds the menus from the command catalogue
(`app/commands/catalogue.rs`, [frame.md](frame.md#menus)): each menu's
groups in order, a separator between them, and a submenu for the groups
`catalogue::SUBMENUS` names (File New, Open, Import, Export; View Snapping,
Layout; Game Game types, Start the game, Inspect). Each item is an `Entry`:

| Entry | Is | Runs |
|---|---|---|
| `Def(&Def)` | a catalogue row | by its `Run`: a `WindowItem` through `run_window_item` (enabled and checked by `item_off`, `item_checked`); a `MenuCommand`'s `Action`; Cut, Copy, Paste through `clip_command` for the panel that had the keys; a page by its key; AppKit's own actions (Hide, Minimize, Zoom ...) down the responder chain |
| `Panel(Panel)` | a row of View → Panels: one of the side panel's (`Panel::closable`) | `App::toggle_panel`, checked while the panel is open |
| `RulesFind`, `RulesSelectAll` | Edit's Find and Select All | the source editor with the keyboard, including Monaco when the Rules web view is active |
| `Live(row)` | a row of Game's Play on or Bots ([below](#play-on-and-bots)) | `Studio::run_live` |

The Codex rows are for agents and are in no menu. An off item's
tooltip in the window's menus says why; on macOS the reason is in the
command pane and `shell.menus`.

What each menu holds is in [frame.md](frame.md#menus). The window's row
(`window_rows`) leaves out the system's own items and what the signed-in
account is not shown, and has no app menu: About ends Help, and Restart ick and Quit end
File. `shell.capture {menu}` draws one open, by its title.

### Play on and Bots

Game's **Play on** and **Bots** stand before Play in the headset, in ick's own
menu and in the system's. Their rows are data (`native_menu::choice::Choice`),
listed once for every place that has them.

| Submenu | Rows | Listed by | Run by |
|---|---|---|---|
| Play on | This computer, each device with how it is, a rule, Join a running game, Link a device | `play_on::choices` | `play_on::run` |
| Bots | None to 15, a rule, How well they play | `launch_options::bot_choices` | `launch_options::run_bots` |

The system's bar is made again when a device comes or goes, and its checks and
words follow at the pace of an idle window. It shows how a device is in
brackets after its name. A row that is picked acts on the device by its id, so
one that has gone since does nothing and says so. The bots' rows are off with no
level open and for a mission.

## About

About ick is a `WindowItem` (`WindowItem::About`), not AppKit's standard
panel: ick draws its own About window (`src/ui/about.rs`) on every host.
The item, the command pane and `shell.dialog {id: "about"}` open it; it is
a window-drawn dialog, so a headless Studio refuses it
(`app::dialogs::DIALOGS`).

```text
+----------------------------------------------------------------------+
| About ick                                                          x |
| +------+  ick                                         +-----------+  |
| | mark |  The Halo 2 editing kit, again.              |           |  |
| +------+  Version, Commit, Built, Platform            |   photo   |  |
|           After H2EK -----------------------------    |  240x480  |  |
|           the homage, wrapped to the column           |           |  |
|           Where things are -----------------------    |           |  |
|           [Cmd+K] Command pane  [Cmd+/] All shortcuts  +-----------+  |
|           Credits, the source link                    |  caption  |  |
|                                                       +-----------+  |
|                                           [ OK ] [Copy version info] |
+----------------------------------------------------------------------+
```

| Part | Holds |
|---|---|
| Left | ick's [portrait](#icks-mark) at 96 pt, rendered by `app_icon::ick::icon` with an optional [logo override](#the-logo-slot) |
| Middle, 360 pt | the name and what ick is; Version, Commit (sha on branch), Built and Platform as `theme::kv` rows (`app::BuildInfo::baked`, the game watermark's commit, branch and build time from `crates/apps/app/build.rs`); **After H2EK**, the homage; **Where things are**, key hints from the shortcut table (`app::shortcuts::text`, `panel_text`: Command pane, All shortcuts, Play), two to a row when both fit; **Credits**, the source link and the trademark line. Every line wraps at the column's edge (`controls::note`, `kv`); text that outgrows the column scrolls it, nothing is cut |
| Right | the photo card (`ui::about::photo_card`) |
| Footer | **OK** closes the dialog. **Copy version info** beside it copies the build rows to the clipboard and reads **Copied** for 1.5 s. Return, Escape and the close button dismiss the dialog |

The photo card is an homage to the Halo 2 Editing Kit's Error Report,
which showed a photo captioned ".ASS Error!" (`.ass` was its export
format). `ui::about::photo_card` draws it.

| | |
|---|---|
| Photo | fills a 240 x 480 pt frame (1:2 portrait) edge to edge |
| Caption band | 36 pt below the photo, Studio's `BG`, a 1 pt rule between them: "Not this .ASS again" in white, SemiBold 18, centred; smaller where it would cross the card's edges (`caption_size`) |
| Border | 1 pt `CONTROL_BORDER` round the card, inside it |
| Image | About reads `ass.jpg` from the user's ick folder once per process. A missing or unreadable photo falls back to the bundled `crates/apps/studio/assets/about/ass.jpg` |
| Bundled picture | 1102 x 1704 px, centred on the middle 852 px of the width |
| Other sizes | scaled to cover the frame, centred, overflow cropped, never stretched |

Keep personal artwork in the `ick` folder under the [host config directory](../../runtime/vfs/storage.md#host-directories)
(`~/Library/Application Support/h2recomp/ick/` on macOS). Save the photo
as `ass.jpg` and the [icon](#the-logo-slot) as `logo.png`. Restart ick
after replacing either file. Both files stay outside the checkout.

The Problems pane always uses the bundled picture. It scales the card to the pane's height
(`ui::about::card`: the photo kept 1:2 in whole points, the band at least
16 pt), in its corner when the checks finish with no errors and some
warnings, as H2EK's Error Report did.

### The logo slot

ick uses the first readable `logo.png` in the user's ick folder or
`crates/apps/studio/assets/about/`, in that order. If neither loads,
ick uses its [embedded portrait](#icks-mark).

| | |
|---|---|
| File | any PNG (colour or grey, with or without alpha), square; a wider or taller one is centre-cropped to a square |
| Read | once per process from `app_icon::ick::artwork_dir()`, then `app_icon::ick::LOGO_PATH` in the build checkout |
| Used by | the About window's left column, the unbundled `h2studio` Dock tile and `ick.app`'s `AppIcon.icns`, which `h2 update` and `just mac-studio-dock` write. All take `app_icon::ick::icon`, which scales the logo to each size (each pixel the alpha-weighted mean of the pixels under it) |
| Size | 1024 x 1024 px covers every iconset size; draw it on Apple's grid (an 824 px plate) to match other Dock icons |
| Git | `.gitattributes` keeps the bundled icon and photo available in checkouts without LFS |

### ick's mark

`app_icon::ick` embeds `crates/apps/app-icon/assets/ick.png`, a 1024 px
square portrait of Cortana with the ick wordmark. The binary can render
every size without access to the build checkout.

If the embedded PNG fails to decode, `render` draws a fallback mascot.

```text
+--------------------------+
|   .--------.             |  the head: accent violet #9B8AFF, scanlined,
|  /  ^   --  \  ,||,      |  plasma-cyan #2DD4E8 rim, leaning back from
| |  (o_ )(o_) | |  |      |  a palm raised at it; one brow up, the other
| |   ~~~~~~   | '--'      |  flat; half-lidded eyes sliding right; a wavy
|  '----------'            |  grimace
|         i c k            |  the wordmark, bold and round, a light tint
+--------------------------+  of the accent; all on Studio's dark plate
```

| Size | Shows |
|---|---|
| Above 32 px | the head and its hand above the wordmark "ick" (`FACE_WITH_WORD`, `word`) |
| 32 px and below | the head alone, larger, without the hand, scanlines or word; rounder, lidless eyes (`FACE_ALONE`) |
| 16 px | also without the brows: the eyes and the mouth |

Strokes keep a minimum width in pixels, so a line survives small sizes.
The scanlines fade out where a line would be under 3 px.

| Where | How |
|---|---|
| About window | a 256 px `icon`, uploaded once, drawn at 96 pt |
| Unbundled `h2studio` Dock tile | `app_icon::set_dock_icon_png` with a 512 px `ick::png` (`src/main.rs`); from `ick.app` the bundle's icon stays |
| `ick.app` | `AppIcon.icns` from `ick::png` at the ten iconset sizes, `iconutil` ([building.md](../cli/building.md#ick-in-the-dock)) |

## Frame protocol

At startup `Studio::install_native_menu` builds the NSMenu (`appkit::install`)
and sets `native_menu`. Each item's tag is its index in `native_menu::flat`.

Every frame `native_menu_frame` works out
each item's `State`: enabled, checked and its title. The title is the
catalogue label, except a `MenuCommand`'s, which is `MenuItem::title`: Undo
and Redo name the step they take ("Undo Set position"), and whose it is
when its editor is behind the page in front ("Undo Set position in
ascension"), while they can run.

With the source caret active, Undo and Redo use the draft's text history.
Their titles are **Undo** and **Redo**, and the menu disables a command
when that history has no step for it.

`appkit::sync` sets only what changed since the last frame, so AppKit
sees a `setTitle:` only when the step changes. The frame then runs the picks
handed to it. The window's row shows the same titles.

The AppKit target records the tag, its destination and whether its key or
the item itself was picked (`Pick`, from the application's current event:
`By::pressed`). `about_to_wait` wakes the redraw so the next frame can deliver
the action even if focus has moved. Before that frame `take_menu_picks` hands
each pick over: to the item, or to the page in front ([below](#a-key-the-page-has-its-own-row-for)).

## Key equivalents

An item's key is the one the shortcut table gives its catalogue row
(`app::shortcuts`, `Def::shortcut`), parsed by `Key::parse`. AppKit takes the key before
the window sees it, so only chords the system can own become equivalents:
those with Cmd or Ctrl, and function keys. A bare letter (W, E, R, X, F)
stays with the window. Cut, Copy, Paste, Undo, Redo, Duplicate and Delete
and Snap to ground (their meaning depends on the focused panel or text
field), Export map, Back and Forward (their keys mean another thing on
other surfaces) and Preview in game show no equivalent; their
keys still reach the window's shortcut handling.

### A key the page has its own row for

Where the page in front has a row of its own for a menu item's chord
(`shortcuts::claims`), the key does what the page says: Cmd+N on Home opens
the Home creation list. In the editor it opens New with Level selected. The item clicked always does
what it says.

| Picked | Page in front | Runs |
|---|---|---|
| with a click, or Return in the open menu | any | the item |
| with its key | has no row for the chord, or the item's own | the item |
| with its key | has another row for it | the page's: the chord is pressed in the window (`interact::press`), once however long it is held |
| with its key, the caret in the page's own text (a script) | has another row for it that works while typing (`Shortcut::typed`) | the page's |
| with its key, the caret in any other text field | any | the item |
| with its key, while the game or the Rules editor has the keyboard, or another window is in front | any | the item |

The table says which rows work in the page's own text, and the keys Option
shows follow it (`shortcuts::here`). The page says its text is typed in with
`interact::document_text`. The source canvas handles Edit's clipboard
commands, Find, Select All and source Undo and Redo. The Rules editor's
own Cmd+S is the item, which records its model.

With the macOS Rules spike enabled, the child first responder gets the
system Cut, Copy, Paste and Select All actions. Undo, Redo and Find become
menu equivalents targeting its Monaco model. Leaving the child restores
the panel key handling above. File > Save and Cmd+S record the front
disposable model and its version in `rules.view`.
