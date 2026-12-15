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
| File | New ▸, Open ▸, Save, Close scenario, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, the two write rules |
| View | Frame scenario, Frame selection, Gizmo ▸, Snapping ▸, Halo 1 overlay, Environment, Review, Chat, Layout ▸ (Lock layout, Side panel, Side panel on the other edge, Reset layout), Panels ▸ (every side and drawer panel, [frame.md](frame.md#docking)) |
| Go | Command bar, Quick open, Get Started, World, Back, Forward, Next and Previous tab |
| Game | Play, Stop, Pause, Resume, Step, Edit, Preview in game, the game switches, Pending edits |
| Window | Minimize, Zoom, Bring All to Front |
| Help | Keyboard shortcuts |

Content and Engine are the global bar's ribbons, not menu bar menus.
Without the system menu bar (`native_menu` off) `window_menu_bar` draws the
same rows, keys and states in the window.

## About

About ick is a `WindowItem` (`WindowItem::About`), not AppKit's standard
panel: ick draws its own About window (`src/ui/about.rs`) on every host.
The item, the command bar and `shell.dialog {id: "about"}` open it; it is
a window-drawn dialog, so a headless Studio refuses it
(`app::dialogs::DIALOGS`).

```text
+--------------------------------------------------------------+
| About ick                                                  x |
|  ick   the Halo 2 editing kit, again: h2studio, ...   [ OK ] |
|        H2EK and the .ASS Error! homage             +--------+ |
|        commit, branch, build time                  | photo  | |
|        credits                                     |240x480 | |
|                                                    |.ASS Err| |
+--------------------------------------------------------------+
```

| Column | Holds |
|---|---|
| Left | the wordmark (`theme::wordmark`) |
| Middle | what ick is, the H2EK lineage and the homage, the build (`app::BuildInfo::baked`, the game watermark's commit, branch and build time from `crates/apps/app/build.rs`), the credits |
| Right | OK at the top right, then the photo frame |

The photo frame is an homage to the Halo 2 Editing Kit's Error Report,
which showed a photo captioned ".ASS Error!" (`.ass` was its export
format). `ui::about::ass_error` draws it:

| | |
|---|---|
| Frame | 240 x 480 pt (1:2 portrait) |
| Caption strip | ".ASS Error!", white on dark, SemiBold, over the bottom 56 pt inside the frame |
| Image | `crates/apps/studio/assets/about/ass.jpg`, compiled in (`include_bytes!`), decoded once |
| Expected size | 480 x 960 px (2x for Retina), under 200 KB |
| Other sizes | scaled to cover the frame, centred, overflow cropped, never stretched |

`.gitattributes` keeps `crates/apps/studio/assets/about/*.jpg` out of LFS,
so `include_bytes!` reads the picture, not a pointer. To swap it, save a
JPEG at that path (`sips -Z 960 in.jpg --out ass.jpg` on macOS: the longest edge at 960 px; ick crops the rest).

The Problems drawer draws the same widget, scaled to the drawer's height,
in its corner when the checks finish with no errors and some warnings, as
H2EK's Error Report did.

## Frame protocol

At startup `Studio::install_native_menu` builds the NSMenu (`appkit::install`)
and sets `native_menu`; `menu_bar` then draws nothing. Each item's tag is
its index in `native_menu::flat`. Every frame `native_menu_frame` works out
each item's `State`: enabled, checked and its title. The title is the
catalogue label, except a `MenuCommand`'s, which is `MenuItem::title`: Undo
and Redo name the owner they act on ("Undo in ascension") while they can
run. `appkit::sync` sets only what changed since the last frame, so AppKit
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
