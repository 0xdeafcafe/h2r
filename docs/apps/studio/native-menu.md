# The macOS menu bar

Status: Built (written without a macOS build or run; check it in the window).
Code: `crates/apps/studio/src/ui/native_menu.rs` (the menus as data, the Studio side), `src/ui/native_menu/appkit.rs` (the NSMenu), `src/ui/menu_commands.rs`, `src/app/commands/menu_bar.rs`. Tests: `src/ui/native_menu.rs`.
Switch: none.

On macOS Studio's menus are the system menu bar's. Elsewhere, and in the
headless screenshots, they are drawn in the window (`Studio::menu_bar`).

## One command list

`native_menu::menus` lists the menus; each item is an `Entry` that runs the
code the window's menu runs:

| Entry | Is | Runs |
|---|---|---|
| `Window(WindowItem)` | a row of `menu_bar::menu_items!` | `run_window_item`; enabled and checked by `item_enabled`, `item_checked` |
| `Command(MenuCommand)` | a command of `app::commands` (Save, Undo, Quit ...) | its `Action`, enabled when `MenuCommand::item` has one |
| `Clip(Command)` | Cut, Copy, Paste | `clip_command` for the panel that had the keys |
| `Home`, `Review`, `Chat`, `CheatSheet` | the View and Help rows of the window's menu | the same toggles |
| `Std(Std)` | About, Hide, Hide Others, Show All, Minimize, Zoom, Bring All to Front | AppKit's own actions, down the responder chain |
| `Dock(DockItem)` | Reset layout, a layout preset, a panel | `App::reset_layout`, `App::toggle_panel`; a panel's row is checked while it is open |

| Menu | Holds |
|---|---|
| Studio | About, Hide, Hide Others, Show All, Quit |
| File | the open, export and import items, Save |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, the command bar, quick open, the two allow switches |
| View | frame, focus, the gizmo and snap items, overlay, Home, Review, Chat, Reset layout |
| Game | the `View / Game` items: Play, Stop, Pair ... Edit |
| Window | Minimize, Zoom, Bring All to Front, then Reset layout, the Default, Mapping and Content layouts, and a row for every panel of the dock ([frame.md](frame.md#docking)) |
| Help | Keyboard shortcuts |

The window's own menu holds a few more things that depend on the front
document (its Check and Links submenus, the Preview switch, the project
chip). On macOS they are reached through the command bar and the bar's
buttons.

## Frame protocol

At startup `Studio::install_native_menu` builds the NSMenu (`appkit::install`)
and sets `native_menu`; `menu_bar` then draws nothing. Each item's tag is
its index in `native_menu::flat`. Every frame `native_menu_frame` sets the
enabled and check state that changed (`appkit::sync`) and runs the picks
queued since (`appkit::take_picks`).

The AppKit target records the tag and its destination when the user picks
the item. `about_to_wait` wakes the redraw so the next frame can deliver
the action even if focus has moved.

## Key equivalents

An item's key is the one the shortcut table gives it (`app::shortcuts`,
`WindowItem::info`), parsed by `Key::parse`. AppKit takes the key before
the window sees it, so only chords the system can own become equivalents:
those with Cmd or Ctrl, and function keys. A bare letter (W, E, R, X, F)
stays with the window. Cut, Copy, Paste, Undo, Redo, Duplicate and Delete
(their meaning depends on the focused panel or text field), and Export map
(its key means another thing on other surfaces) show no equivalent; their
keys still reach the window's shortcut handling.

With the macOS Rules spike enabled, the child first responder gets the
system Cut, Copy, Paste and Select All actions. Undo, Redo and Find become
menu equivalents targeting its Monaco model. Leaving the child restores
the panel key handling above. File > Save and Cmd+S record the front
disposable model and its version in `rules.view`.
