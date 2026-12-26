# The macOS menu bar

Status: Built (written without a macOS build or run; check it in the window).
Code: `crates/apps/studio/src/ui/native_menu.rs` (the menus as data, the Studio side), `src/ui/native_menu/appkit.rs` (the NSMenu), `src/ui/menu_commands.rs`, `src/app/commands/catalogue.rs`, `src/app/commands/menu_bar.rs`. Tests: `src/ui/native_menu.rs`.
Switch: none.

On macOS Studio's menus are the system menu bar's. Elsewhere, and in the
headless screenshots, they are drawn in the window (`Studio::menu_bar`).
The app menu is named for ick (the binary is `h2studio`, launched with
`h2 studio`), from `brand::PRODUCT`.

## One command list

`native_menu::menus` builds the menus from the command catalogue
(`app/commands/catalogue.rs`, [frame.md](frame.md#menus)): each menu's
groups in order, a separator between them, and a submenu for the groups
`catalogue::SUBMENUS` names (File New, Open, Import, Export; View Gizmo,
Snapping, Layout). Each item is an `Entry`:

| Entry | Is | Runs |
|---|---|---|
| `Def(&Def)` | a catalogue row | by its `Run`: a `WindowItem` through `run_window_item` (enabled and checked by `item_off`, `item_checked`); a `MenuCommand`'s `Action`; Cut, Copy, Paste through `clip_command` for the panel that had the keys; a page by its key; AppKit's own actions (Hide, Minimize, Zoom ...) down the responder chain |
| `Panel(Panel)` | a row of View → Panels: a side or drawer panel (`Panel::closable`) | `App::toggle_panel`, checked while the panel is open |
| `RulesFind`, `RulesSelectAll` | Edit's Find and Select All while the Rules editor has the keys | its Monaco model |

Agent-only rows (Codex, Account) are not in the menu bar. An off item's
tooltip in the window's menus says why; on macOS the reason is in the
command bar and `shell.menus`.

| Menu | Holds |
|---|---|
| ick | About ick, Hide ick, Hide Others, Show All, Quit ick |
| File | New ▸, Open ▸, Sources (Games, Imports...), Save, Close scenario, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, the two write rules |
| View | Frame scenario, Frame selection, Gizmo ▸, Snapping ▸, Halo 1 overlay, Environment, Review, Chat, Layout ▸ (Lock layout, Side panel, Side panel on the other edge, Reset layout), Panels ▸ (every side and drawer panel, [frame.md](frame.md#docking)) |
| Go | Command bar, Quick open, Home, World, Back, Forward, Next and Previous tab |
| Game | Play, Stop, Pause, Resume, Step, Edit, Preview in game, the game switches, Pending edits, Inspect (Session, Rendering, Objects, VR) |
| Tools | Component kit (a page of the strip, [frame.md](frame.md#tool-pages)) |
| Window | Minimize, Zoom, Bring All to Front |
| Help | Keyboard shortcuts (a page of the strip, [frame.md](frame.md#tool-pages)) |

Maps, Modes and Assets are the global bar's ribbons, not menu bar menus.
Without the system menu bar (`native_menu` off) `window_menu_bar` draws the
same rows, keys and states in the window.

## About

About ick is a `WindowItem` (`WindowItem::About`), not AppKit's standard
panel: ick draws its own About window (`src/ui/about.rs`) on every host.
The item, the command bar and `shell.dialog {id: "about"}` open it; it is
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
|           [Cmd+K] Command bar  [Cmd+P] Quick open     +-----------+  |
|           Credits, the source link                    |  caption  |  |
|                                                       +-----------+  |
| [Copy version info]                                           [ OK ] |
+----------------------------------------------------------------------+
```

| Part | Holds |
|---|---|
| Left | ick's [portrait](#icks-mark) at 96 pt, rendered by `app_icon::ick::icon` with an optional [logo override](#the-logo-slot) |
| Middle, 380 pt | the name and what ick is; Version, Commit (sha on branch), Built and Platform as `theme::kv` rows (`app::BuildInfo::baked`, the game watermark's commit, branch and build time from `crates/apps/app/build.rs`); **After H2EK**, the homage; **Where things are**, key hints from the shortcut table (`app::shortcuts::text`, `panel_text`: Command bar, Quick open, All shortcuts, Play), two to a row when both fit; **Credits**, the source link and the trademark line. Every line wraps at the column's edge (`controls::note`, `kv`); text that outgrows the column scrolls it, nothing is cut |
| Right | the photo card (`ui::about::photo_card`) |
| Footer | **Copy version info** at the left puts the build rows on the clipboard (one `label: value` line each, after `ick (h2studio)`) and reads **Copied** for 1.5 s; **OK**, the primary, at the right, carries the Enter ring. Enter, Escape and the close button dismiss the window |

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

The Problems drawer always uses the bundled picture. It scales the card to the drawer's height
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
and sets `native_menu`; `menu_bar` then draws nothing. Each item's tag is
its index in `native_menu::flat`.

Every frame `native_menu_frame` works out
each item's `State`: enabled, checked and its title. The title is the
catalogue label, except a `MenuCommand`'s, which is `MenuItem::title`: Undo
and Redo name the owner they act on ("Undo in ascension") while they can
run.

`appkit::sync` sets only what changed since the last frame, so AppKit
sees a `setTitle:` only when an owner changes. The frame then runs the picks queued since
(`appkit::take_picks`). The window-drawn bar shows the same titles.

The AppKit target records the tag and its destination when the user picks
the item. `about_to_wait` wakes the redraw so the next frame can deliver
the action even if focus has moved.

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

With the macOS Rules spike enabled, the child first responder gets the
system Cut, Copy, Paste and Select All actions. Undo, Redo and Find become
menu equivalents targeting its Monaco model. Leaving the child restores
the panel key handling above. File > Save and Cmd+S record the front
disposable model and its version in `rules.view`.
