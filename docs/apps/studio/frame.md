# The frame: Content, Chain, Bench

[Home](home.md#home) stays pinned first in the strip. Studio opens there on
an ordinary launch. From Home you can open a level, start a scenario,
continue a session or open Devices, Packages, Game content or Games.

**Games** is its own tab: it shows the disc folder's sources by game, installs them and opens their maps ([home.md](home.md)), or starts a new map from a starter; **File > Sources > Games** opens it. **Go → Home** (Cmd+1) brings Home forward while the map and its edits remain open.

An open workspace has a global bar, a viewport or tag browser, the **Chain**
of links, the **Bench** for the selected item, and the **Drawer** for
supporting tools. A hop adds a link without closing documents.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the tag library holds: the tags of every map |
| Package | a group of changes you want to release; saves go to the working package ([The package chip](#the-package-chip)) |
| Tag | one file of the tree, by path and type |
| Scenario | a level's `scnr` tag, the root of the level |
| Resources | cache data that no tag owns |

| Part | Scope | State |
|---|---|---|
| Global bar | global | **Maps**, **Modes**, **Assets**, [**Devices**](agent-api/agent-api-workspace.md#device-builds), **Live**, the package chip (`Package: <name> · <n>  ● <k> unsaved`, [The package chip](#the-package-chip)), reload status, **Search** (⌘K), and at the right the active game and its session menu. `chain.get` reports the write target, the waiting count and the game under `global`. |
| Documents | open pages and editors | one row with **Home** first, then **World**, Scripts and Cinematics with a level open, followed by other pages and documents. The page in front is raised with an accent rule. The tag library is not a tab: it is the sidebar at the window's left ([The tag library sidebar](#the-tag-library-sidebar)). The Scenarios picker is in the bar's Maps menu |
| Chain | your path | breadcrumbs for followed links at the right end of the document row (`ui/chain_row.rs`, drawn by `ui/document_tabs.rs`). The level tab represents the root scenario |
| Here | the page in front | the scenario viewport, or the page the strip lights; the tag library sidebar stands beside the document's pages and the tag tools |
| Bench | one asset | the active editor. A tag's form is a [screen](screens.md) of its own, and the editor of its kind the whole Bench: the head's write chip and **Save**, the tabs, then the editor and the aside by width ([tag-editing.md](tag-editing.md#the-tag-sheet)) |
| Drawer | work waiting or running | Jobs (background tasks and logs), Game sync (what the running game has and waits for, and one line to the [Changes page](changes-page.md) while anything is unsaved; generation), Problems, Console, Review (agents' work for your verdict, [Reviewing agent work](guide/editor-guide-content.md#reviewing-agent-work)) |

## The window

```text
 +-------------------------------------+-------------------------------------+
 | Maps ▾ Modes ▾ Assets ▾ Devices Live ▾ Package: Unsorted · 0 ▾  ⌘K  • game ▾ |
 | Home  World  Scripts  Cinematics   ascension  |  warthog   hud All scenarios |
 +-------------------------------------+-------------------------------------+
 | Setup ▾    More ▾  Camera ▾  View ▾ | Outliner                      › | ▣ |
 |                                     +-------------------------------------+
 |          Scenario viewport          | ▣ Regret  5 BSPs · 93,509 faces     |
 |                                     | [ Filter placements             ]   |
 |                                     | ▸ ⌖ Level details                   |
 |                                     | ▸ ⚔ Weapons                     54  |
 |                                     | ─── Properties ──────────────────── |
 | [▶] |▒▒░░☀░░▒▒| 14:20  …  ☁ 40%     | Wind y ▬▬▬▬▬▬▬○▬▬                   |
 | Pointer · Camera · Speed · Sel · px  |                                     |
 +-------------------------------------+-------------------------------------+
 | Console   Problems   Jobs   Game sync       Review                                                  |
 +---------------------------------------------------------------------------+
```

**View → Layout** and **View → Panels** control the layout ([Docking](#docking)): three
fixed regions (the page, the side panel at its left or right, the drawer),
a layout kept per workspace, and the lock that keeps it as it is. While the
layout is editable, drag a divider to size the side panel or the drawer; a tag page's outline
and aside have grips of their own.

### Where each kind of item goes

The header is the global bar and the document row; each kind of item has one
place, and none is listed in two (`document_tabs.rs`, a test in
`headless.rs`):

| Item | Place |
|---|---|
| Menus (Maps, Modes, Assets, Live, the package chip, the game's session) | the global bar, and nothing else; the menu bar's menus are the system's ([Menus](#menus)) |
| Device builds and job status | **Devices** in the global bar opens the Devices page; its job status stays on the button. The button stays at rest while the page is open: the strip's tab is the one mark of the open page (`ui::bar`) |
| Open maps and documents (a tag, a script, a package), and the link pages (Session, Rendering, Objects, Devices, Imports, VR, Captures, Packages, Strings, Fonts) | the document row: the link pages first, then the documents, each in open order |
| Documents that do not fit | the **+n** menu at the end of the tabs; no tab is drawn past the window's edge |
| Chain links | the right end of the document row, when the row is 640 points or wider |
| A Map home tool | its icon on the side panel's rail ([Docking](#docking)) |
| Drawer panels | the drawer row's tabs |
| The Inspector | the side panel, while no World tool is in front |
| The viewport's own controls | the World toolbar, inside the World panel |

### The package chip

A package is a group of changes you want to release. The bar's chip names
the **working package**, the one every Save goes to (`ui/package_bar.rs`,
counts from `app/changes.rs`):

```text
 Content ▾  Engine ▾  Devices  Live ▾ │ Package: Reach BR · 12  • 3 unsaved ▾ │  Search ⌘K
                                      ┌──────────────────────────────────────────┐
                                      │ ▌Reach BR             12 changes · v2    │
                                      │   Unsorted             5 changes         │
                                      │   Lockout night        31 changes · v1   │
                                      │   All packages…                          │
                                      │ ──────────────────────────────────────── │
                                      │ ＋ New package…                          │
                                      │   Save to                             ›  │
                                      │   Open Changes                           │
                                      └──────────────────────────────────────────┘
```

| Part | What it is |
|---|---|
| `Package: <name> · <n>` | The working package's display name (its ID in the tooltip) and its changes: each patch, and each item no patch lowers to |
| `• <k> unsaved` | The edits Quit asks about. The tooltip says where they go at the next Save: `3 unsaved edits → Reach BR` |
| Amber | Saves go to Unsorted and it holds changes |
| Menu rows | The working package (marked), **Unsorted**, the five packages written last, each with `<n> changes · v<release>` |
| **All packages…**, **Open Changes** | The [Changes page](changes-page.md) on the working package: every local package and its rows, the shown package's History, and the stack with its switches and load order |
| **New package…** | Names a package and makes it the working one |
| **Save to ›** | Lists the other packages: one Save of every unsaved edit there, the working package left as it is (`App::save_all_to`). Off while nothing is unsaved |

**Unsorted** is the local package `scratch` (`patch_store::SCRATCH_LABEL`),
always listed and made on the first save into it. Every save with no package
chosen goes there, of every kind and from the agent API (`App::save_package`),
and its receipt says so. Nothing asks first. What is in it is saved and
applied to builds; Export refuses it, "Move these into a package first:
Unsorted cannot be released".

A tag page's head chip names the package and where saves apply
(`Package: Unsorted · Lockout only`). Its menu picks another package.
The Save receipt's **Applies to** menu moves the tag's saved changes
between this map and every map that has the tag
([tag-editing.md](tag-editing.md#save-and-live)).

### Menus

Every command is one row of the command catalogue
(`app/commands/catalogue.rs`): its id, its one label, a one-line
explanation, its key from the shortcut table (`app/shortcuts.rs`), when it
applies and why not, and its one place. The menu bar, the bar's Maps,
Modes and Assets ribbons, the command bar (⌘K) and `shell.menus` all read it, so
a command has the same label, key and reason everywhere.

```
catalogue ──► menu bar (macOS NSMenu, or drawn in the window)
    │     ──► Maps, Modes, Assets ribbons in the global bar
    │     ──► command bar rows (place · explanation or reason)
    └─────► shell.menus / shell.menu
```

| Menu | Holds |
|---|---|
| Studio | About, Hide, Hide Others, Show All, Quit |
| File | New ▸ (picture, scenario from mesh), Open ▸ (disc or map, maps folder, package), Sources (Games, Imports...), Save, Close scenario, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, the two write rules. Edit follows the panel with the keys |
| View | Frame scenario, Frame selection, Gizmo ▸, Snapping ▸, Halo 1 overlay, Environment, Review, Chat, Layout ▸ (Lock layout, Side panel, Side panel on the other edge, Reset layout: the fixed regions, as `layout.set` sets them), Panels ▸ (the side and drawer panels) |
| Go | Command bar, Quick open, Home (Cmd+1), World, Back, Forward, Next and Previous tab |
| Game | Play, Stop, Pause, Resume, Step, Edit, Preview in game, the game switches, Pending edits, Inspect (Session, Rendering, Objects, VR) |
| Tools | Component kit |
| Window | Minimize, Zoom, Bring All to Front |
| Help | Keyboard shortcuts |
| Maps (bar) | Scenarios, New scenario..., Forge, Lightmaps. Forge and Lightmaps need an open scenario |
| Modes (bar) | Game types (every game type, a row per `.rules` file; its presets are on its page), Skulls, Campaigns, Firefight, Siege, Rules script, Playlists (a Live admin's alone) |
| Assets (bar) | Tag library, Strings, Fonts, UI screens, HUD, Pose, Extract, Captures (Theater's clips are inside it) |

The ribbons are one list each, with no group headings. Cinematics, Place
water, Check and the playlist file rows are command bar rows only. The
old ids `game-variants` and `clips` name Game types and Captures
(`catalogue::RENAMED`). Tests in `catalogue.rs` hold that no id
sits in two menus, no key is bound twice, and every id the menus had
before resolves to one place.

### Pages and focus

The window shows one page at a time. One description names it
(`app/shell/view.rs`): `ui/frame.rs` draws the body it names,
`ui/document_tabs.rs` lights its tab, and `shell.tabs` answers it under
`frame`.

```
app state ──► App::front_page ──► App::page_body ──► ui/frame.rs draws it
                    │
                    ├──► ui/document_tabs.rs lights its tab
                    └──► shell.tabs {frame}
```

`App::front_page` takes the first that holds:

| # | When | Page |
|---|---|---|
| 1 | the chain is on a link page's link | that link page, Home (`home`) among them |
| 2 | a library tag is open with no tab and no level | Tag, a page of its own that shows only while in front |
| 3 | the map's tab is in front, or none with a level open | World, or Scripts or Cinematics while the level's tools are in front on that tab |
| 4 | another tab is in front | that document |
| 5 | nothing else is open | Home |

Home is a permanent link page. **Go → Home** (Cmd+1) brings it forward.
The strip, the bar and the drawer stay in place. Opening a level, a
package or a file brings it in front of Home.

| Page | Key | Body it draws |
|---|---|---|
| Home | `home` | its own page (`page:home`): [Needs attention](home.md#needs-attention) when there are repairs, the hero, recent levels and start tiles (`first_start`) |
| World | `world` | the dock. Pinned after Home while a level is open. The map's tab is this page |
| Scripts, Cinematics | `scripts:<map>`, `cinematics:<map>` (`scripts`, `cinematics` for the open level) | their own body. They are the open level's: another level's key is refused |
| Session, Rendering, Objects | `session`, `rendering`, `objects` | its own page (`page:<key>`): `ui::engine_session`, `ui::engine_rendering`, `ui::engine_objects` |
| Devices | `devices` | its own page (`page:devices`): device builds |
| Games | `games` | its own page (`page:games`): the disc folder's sources by game and the package lists, a source list beside the picked source ([home.md](home.md#the-games-page)) |
| Imports | `imports` | its own page (`page:imports`): the Halo 1, Halo 3 and Campaign Evolved conversions, the maps on the left and the picked map beside them ([imports.md](imports.md)) |
| Pose | `pose` | its own page (`page:pose`): the Pose page ([pose-studio.md](pose-studio.md)) |
| Make, Image editor, Model editor, History, Clouds, Keyboard shortcuts, New picture, Generate lightmaps, Component kit | `make`, `image-editor`, `model-editor`, `history`, `clouds`, `shortcuts`, `new-asset`, `generate-lightmaps`, `kit` | its own page (`page:<key>`): the tool, under its page header ([Tool pages](#tool-pages)) |
| VR, Captures, Packages, Strings, Fonts | `vr`, `films`, `packages`, `strings`, `fonts` | `bench` (full width), the link with its head |
| UI, HUD | `ui`, `hud` | `bench`: their tool's document tab, open with no screen or HUD in it |
| Textures | `textures` | `bench` with the bitmap list, canvas and inspector. The tab opens even with no scenario selected |
| Playlists, Skulls, Campaigns, Game content | `playlists`, `skulls`, `campaigns`, `game-content` | `bench`: a tab of its own, open with nothing in it until it is closed |
| Game content | `game-content`, or `game-content:<kind>` for one kind of row (`variant`, `clip`, ...) | `bench`: the Game setup document's list (`game_setup.hub`). Closing it hides it, with no prompt |
| The game type page | `rules`, or `game-type:<game type>` (`game-type:Slayer (built in)`) | `bench`: the script editor and its Script, Variants and Map setup lenses. One tab; another game type replaces the script through Save, Discard or Cancel (`App::rules_replace`) |
| An item | `tag:<group>:<path>`, `package:`, `item:`, `voice:`, `forge:`, `film:<path>`, `shot:<path>`, `clip:<in>-<out>:<film>` | the tab or page the item opens in: a tag's tab, a Forge variant's, Captures for a film, a shot or a clip |
| A document | its tab's key | `bench` for playlists, a script, the setup pages, a screen, a HUD or a package, and for a voice, a Forge variant or a package item with no level open; the dock for the map, a tag, and a tool's document its tag's link brought |

**Link pages.** A link page is a page a chain link opens with no document
tab of its own (`LinkPage`): `game:vr`, `game:session`, `game:rendering`,
`game:objects`, `devices:builds`, `imports:Imports`, `films:`/`film:`/`shot:`,
`pkg:`, `text:`, `font:`, `pose:`, which the Assets ribbon, `pose.open` and
`shell.open` open, and the tools' `tool:<key>`. The inspector shows a game face
(`game:face/...`) on the Bench of the page in front.

Home is always in the strip. Each other link page joins the strip the
first time its link comes to the front (`App::sync_pages`). Selecting
its tab returns to the link it was left on.

Middle-click or **Close page** removes an unpinned link page. When it
was in front, Studio shows the front document, then the newest remaining
link page, then Home (`App::close_link_page`). Closing the last tag or
tool tab with no level open also returns to Home.

Link pages draw outside the dock. The Inspect pages, Devices, Imports,
Pose, Extract and the tool pages draw their own page. The others use
the full-width Bench.

**Opening a page.** Every page opens one way, by its key
(`App::open_page`, run as `Action::OpenPage`): the ribbons' and the menu
bar's rows, the bar's **Devices**, the strip and `shell.open {page}`. There is one
of each page; opening one that is open brings it forward.

| Menu row | Key | With nothing to show |
|---|---|---|
| Game > Session, Rendering, Objects | `session`, `rendering`, `objects` | no game paired: the page says how to start or connect one (`ui::engine_page::offline`) |
| Game > VR | `vr` | no headset: the VR page's own state |
| Assets > UI screens, HUD | `ui`, `hud` | no screen or HUD: the tab opens empty (`Tabs::hold`) and stays until it is closed |
| Devices (the bar) | `devices` | no device: the Devices panel says what is missing |
| File > Imports... | `imports` | no disc folder or store: its list says the folder and the store hold no maps |
| Assets > Pose | `pose` | no map, or no character yet: the page says which and offers **Choose character...** (`ui::pose`) |
| Assets > Extract | `extract` | no map in front: the list says there is nothing to extract |
| Assets > Tag library | `tags` | shows the sidebar and focuses its search; the front page stays. Indexing or empty, the sidebar says so. On a page the sidebar does not stand beside (Home, Games, Devices...) it opens over the page's left edge |
| Assets > Strings, Fonts, Captures | `strings`, `fonts`, `films` | their own empty states |
| Modes > Skulls, Campaigns, Rules script, Playlists (a Live admin's; also Live > Playlists...) | `skulls`, `campaigns`, `playlists`, `rules` | the tab opens empty and stays until it is closed |
| Modes > Game types | `game-content` | Game content, every row |
| Help > Keyboard shortcuts (Cmd+/) | `shortcuts` | every key, found by command, keys or place, with the places in a pane at the left; Cmd+/ again, Escape or Close closes it |

`world`, `scripts` and `cinematics` open the same way, as `home` does as a link page; World,
Scripts and Cinematics need a level (refused without one). The old open
actions are the same opens: `OpenEngineVr` is `vr`, `OpenText` `strings`,
`OpenFonts` `fonts`.

The strip, in order: World and the level's Scripts and Cinematics (while a
level is open), Tags, the link pages in the order they opened, then the
other tabs (`App::strip_pages`). The switch draws the same order. Tabs of
one name are told apart by the nearest part of their key that differs
(`kit · test` beside `kit · other`, `told_apart` in
`ui/document_tabs/words.rs`).


**Deep links.** Every link to a page or an item resolves in one place,
`App::go` (`Dest` in `app/shell/view.rs`; `Action::Go` queues one), so the
same asset opens the same tab from any of them:

| Route | `Dest` |
|---|---|
| A Problems row (`App::open_problem`) | the script (`Key("rules")`), a tag's field (`Field`), a package (`Key`), the browser's reveal (`Level`), a tool (`Tool`) |
| A review (`App::review_open`) | a bitmap's tag (`Doc`), a screen (`Key("ui")`), a tag (`Key`), a plan's read (`Level`) |
| A pick in the viewport over Tags (`ui::dispatch_actions`), a field's placement reference | `Tool(Scenario)` |
| A reference followed in a tag, a row of a tag list (`ui::frame::hop`) | `Hop` (`App::hop_to`) |
| A row of Game content | `Key(row id)`: a map variant opens Forge, a film or a clip Captures |

A route that edits the level brings World forward (`App::open_world`): a
level tool, a placement revealed, a plan's read, block-out turned on, a
viewport pick. World keeps the level tool it was left on; Scripts and
Cinematics give way to it. With no level open the tag library's **All tags** scope shows in the sidebar and the front page stays. No
other code writes the focus: `deep_links_write_no_focus_of_their_own`
(`app/shell_tests.rs`) holds the old writers (a tool switch, a direct tool
write) at zero in the deep-link files.

**Keys.** Shift+Cmd+] and Shift+Cmd+[ step to the next and the previous
page of the strip, wrapping, those its width hides included; Cmd+W closes
the unpinned page in front as **Close page** does (`App::close_front_page`),
Alt+Cmd+W closes the other saved documents and Shift+Cmd+T reopens the
tag tab closed last. They are the catalogue's **Go > Tabs** commands (Next
tab, Previous tab, Close page, Close others, Reopen closed tab;
`catalogue::keyed`), so the key and the menu row are one command.

**Save and Undo follow the page in front.** File > Save and Cmd+S save
the visible page's document (`App::visible_doc`, `App::save_action`):
the tab in front, the map for World, Scripts and Cinematics. Strings
saves the drafts of the map, language and package it lists
(`Action::SaveStrings`; its **Save all** writes the rest), and Fonts
saves the open font as its header's Save does (`Action::SaveFont`);
Home and the other link pages have no Save, and the menu says so.
With a font open, Undo and Redo on Fonts step the font alone
(`EditOwner::Font`). Undo and Redo on Home or another link page take no
step from the editor hidden behind it in place: the editor comes
forward first, then the step runs (`App::edit_run`).

A tab's key stays the same for the tab's whole life (`App::doc_key`):

| Tab | Key |
|---|---|
| The map | `world` |
| A tool's document | its tool id: `playlists`, `ui`, `hud`, `voice`, `skulls`, `campaigns`, `game-content`, `forge`, `package` |
| The game type page | `game-type:<game type>` while a game type is open, else `rules` |
| A tag | `tag:<map>:<group>:<path>`, the map it was opened on |
| A package item shown from its source | `source:<item id>`, so two packages' items of one name are two keys |

The tab store keeps the order tabs were last in front (`Tabs::history`):

| Event | Front |
|---|---|
| A tab comes to the front | it is the most recently used; a tab opened twice is one tab, in the history once |
| An action opens a tool's document | its tab comes to the front; Home gives way to it |
| A level lands after another page came to the front | its tab opens behind that page (`Tabs::opening`, the page in front once its open started) |
| The front tab closes | the most recently used tab left open, then World; with neither, Home |
| A tab behind the front closes | the front stays |
| A tab closes while Home is in front | Home stays |
| Close Home | Home stays pinned first and the front page stays in place |
| The unsaved-changes prompt is cancelled | nothing changes, the history included |

**Closing.** Home and World have no close button. Middle-click and
**Close page** only close unpinned tabs (`ui/document_tabs.rs`).
**File > Close scenario** closes the level after checking for unsaved
edits. Agents close the scenario with `shell.close {doc: "map"}`.

Closing `home` or `world` through `shell.close` is refused. A breadcrumb
close that would drop Home is also refused (`chain.close`).

A setup tab asks first in the pending-edits
list (Cancel, Discard, Save and close), named in it ("closing the Skulls tab"),
about only the drafts the close leaves with no editor (`App::doc_edits`):
a skull set's or a campaign's edits (`PendingEdit::Doc`), and on the game
type page its file, rules and presets in one row with its own Save and
Review (`pending_edits::Draft`). Discard puts back only the rows listed.
Game content's tab only hides.

**The check.** Each frame records the body it drew (`Frame::body_drawn`) and
compares it with the description (`App::check_body`). A frame that draws
another body is a mismatch: written to stderr once when it starts, and kept,
the newest 32.

`shell.tabs` answers the description under `frame`: `front` (the page's
key), `body`, `drawn` (the last frame's), `agrees`, `strip` (each page's
`key`, `title`, `pinned` and `front`; the Cinematics page also its history's
`can_undo` and `can_redo`), `history` (tab keys, least recent
first) and `mismatches` (`count` since the start, `kept`). Each tab also
answers its `key`.

### Tool pages

A tool is a tab; a modal only asks. Every tool or editor Studio has opens
as one page of the strip, never as a window over the frame
(`app/shell/tool_pages.rs`, `ui/tool_pages.rs`):

| Tool | Key | Opened by | Its switch |
|---|---|---|---|
| Make | `make` | the image editor's **Make one like this** and **Make with code** | `maker.ui.open` |
| Image editor | `image-editor` | **Generate** on a bitmap's slot (Textures, a HUD bitmap, a UI picture) | `image_panel.open` |
| Model editor | `model-editor` | a model section entering edit mode | edit mode (`ui::model_edit::sync`) |
| History | `history` | the inspector's and Tags' **History** | `history.shown` |
| Clouds | `clouds` | the Environment tool's Clouds group, the inspector's Clouds panel, a click on the clouds | `environment.clouds_editor` |
| Keyboard shortcuts | `shortcuts` | Help > Keyboard shortcuts, Cmd+/ | none |
| New picture | `new-asset` | File > New > New picture..., File > New, the command bar, `asset.new.open` | `new_asset.form.open` |
| Generate lightmaps | `generate-lightmaps` | the Environment tool's Bake section | `light_bake.dialog.open` |
| Component kit | `kit` | Tools > Component kit | none |

- **One tab each.** Opening a tool that is open brings its tab forward.
  `shell.open {page: "<key>"}` and `shell.dialog {id: "<key>"}` open the
  same tab; `shell.dialog {id, open: false}` closes it.
- **In step.** `App::sync_tool_pages` keeps each switch and its tab
  together from what changed since the last frame: the switch on opens the
  tab, the tab opened turns the switch on, closing either closes the other.
  The model editor's tab follows edit mode: a section entering it brings
  the tab forward unless the tab was closed on that section, and edit mode
  ending closes it.
- **The page.** The [page head](design-standards.md#page-head) (its glyph,
  its name, and the section or bitmap it is on as the subtitle), then the
  tool's controls and body, scrolling under it.
- **State.** A tool's state is the app's, so its tab comes back as it was
  left, and closing it loses nothing: no tool page asks before it closes.

What stays a modal asks a question and blocks: Save, Discard or Cancel; a
destructive confirm; a one-field prompt (Rename, Save to scenario); a pick
from a short list (a tag, a colour, a variant to start from); and the OS
file picker. Each is centred and can't be dragged
([design-standards.md](design-standards.md#views-are-anchored)).

### Docking

The window under the page strip is four fixed regions (`app::dock`, drawn
by `ui/frame/docking.rs`). A panel's region never changes: nothing floats,
nothing is dragged from one region to another, and there are no layout
presets.

```text
+-----------------------------+-+--+---------------------+
| main: the page in front     ||| R | the tool's name     |
| World (the viewport)        ||| A +---------------------+
| (library sidebar at left)   ||| I | side: the Inspector |
|                             ||| L | or a World tool     |
+-----------------------------+-+--+---------------------+
| drawer: Console, Problems, Jobs, Game sync, Review      |
+---------------------------------------------------------+
| drawer row: the five tabs, the status                   |
+---------------------------------------------------------+
```

| Region | Holds | Chosen by |
|---|---|---|
| Library | the tag library sidebar | `frame.library`; folded it is a 40 pt rail ([The tag library sidebar](#the-tag-library-sidebar)) |
| Main | World | the page strip ([Pages and focus](#pages-and-focus)); it never hides |
| Side | the Inspector (the Bench), or one of the World's tools: Outliner, Environment, Geometry, Encounters, Firefight, Siege, Playtests and Simulations, Scripts, Cinematics | the rail; the Inspector shows when no tool is in front (`front_of`) |
| Drawer | one of Console, Problems, Jobs, Game sync and Review, under both | the drawer row (`frame.drawer`); no drawer while none is chosen |

No region draws a tab strip of its own: no `##dock-strip-*` window exists,
over the World. A region with nothing to show now (no
level open, the Inspector while the tools are in front) takes no room.

The World's tools sit on the side panel's **rail** (`rail_tools`,
`rail_rect` in `ui/frame/docking.rs`):

| Rail | Rule |
|---|---|
| Look | A strip of icon buttons, one a tool, along the side panel's outer edge; the front tool's icon is lit and a tooltip names the tool. The tool's name heads its body (`##side-head`) |
| Click | Picks the tool for the map (`choose_level_tab`, so the shortcuts and `chain.layout {level_tab}` agree) |
| Edge | The side panel's edge nearer the window's edge, so the rail follows the panel to the left or the right |
| Short | A rail too short for its icons (the drawer dragged up) scrolls with the wheel and brings the front tool into view when it or the rail's height changes (`rail_reveal`). Under the list, **+N** counts the tools out of view (`rail_hidden`); its tooltip names them and a click lists them to pick from (`rail_more`) |

| Part | Rule |
|---|---|
| Side panel | At the right by default; **View → Layout → Side panel on the other edge** moves it (`layout.set {side}`). **View → Layout → Side panel** hides it (`layout.set {side_open}`) and shows it again; a hidden side panel gives the main region its width. Choosing a World tool (the rail, a menu, `chain.layout {level_tab}`, Maps → Lightmaps) shows it again |
| Width | The tool column takes its width from the window. The Bench share divides the space left beside the library. A drag pins the width (` and `chain.layout {here}` let go of a pinned width); a double-click lets go too (`Dock::side_width`) |
| Drawer | The row's tabs open and close the five panels under the current page; a drag of the divider over the drawer sets its height, a double-click gives it back (`Widths::drawer`). The row stays at the window's foot with its note. A page with no dock (Home, a full-width editor) keeps the drawer under it |
| Menus | View → Panels lists the side and drawer panels, checked while open: a side panel's row shows the side panel (a tool's row also picks the tool) or hides it when it already shows; a drawer panel's row opens or closes the drawer on it (`App::toggle_panel`). **View → Layout → Reset layout** puts both workspaces back to the default |
| Kept | One layout across pages (the side's edge, whether it shows, its pinned width) in the session (`Frame::dock`, `app/restore.rs`). A session kept before the regions were fixed (a tree of places and floating panels) loads with the default layout and the rest of the session (`Dock::restore`) |
| Lock | **Lock layout** stops the divider drags, the side panel's rows and `layout.set`'s side and size keys |

`layout.get` and `layout.set` read and set the regions
([agent-api-workspace.md](agent-api/agent-api-workspace.md#layout)).

While a tag of an open level is on the Bench, the World stays beside it at the
class's share (`ui/frame.rs` `parks_home`), so an edit to the tag shows in the
paired game as it is made. The tag head's **World beside** switch turned off
parks the World. The editor keeps the width beside the tag library sidebar. The game, the camera and the selection are untouched either way,
so going back to the level finds them as they were, and a parked World
releases captured input. A share set for the class in front (below) turns the
switch back to unset, which shows the World.

The Inspector beside the World edits a placement's tags in place
([editor-tags.md](editor-tags.md#the-side-inspector)): no edit there opens
another page.

The viewport's share follows what is in front of the Bench
(`app::bench_share`); a share the user sets beats it, per class.

| Class | In front | Here | Bench |
|---|---|---|---|
| World | Here, a placement, the level's scenario or structure, a brush, a cinematic | 75 % | 25 %, at least 360 pt |
| Form | a tag with no editor of its own, a string table, the Tag data, Bytes, Live and Changes lens of any tag | 50 % | 50 % |
| Editor | the primary lens of a bitmap, material, model, sound, animation, HUD or screen; a package, the game | 20 %, at least 260 pt when the World is beside a tag | 80 % |

The backtick key and `chain.layout {here}` set the share for the class in
front, and let go of a share a divider drag pinned ([Docking](#docking)).
**Reset layout** resets every class. The session keeps each choice in
`"split": {"world": 75, "form": 50, "editor": 20}`.

The Bench keeps 360 pt when both panes fit. The default level editor column
takes at least 440 pt when there is room for a 260 pt preview. A divider
choice uses the normal split and floors.

The World beside a tag keeps its 260 pt minimum when both panes fit.

The standalone Textures, UI Screens, HUD and variant editors and the package
stack use the full work area. The Drawer uses the space above its row when it is open.

| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`), except when the bench in front opened it: a HUD link's HUD tool, a screen link's UI Screens (`sync::brought_by`) |
| the Scenario home's tools, each a panel of the side panel beside the viewport (Outliner, Environment, Geometry, Playtests and Simulations, Scripts, Cinematics) | at Here, the scenario, or a placement in a level; Environment is [light-lens.md](light-lens.md) |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| Home in place of the Bench | nothing open |

The sidebar's level scope, named after the level, shows the tags of the current map
([Scenario tags](#map-tags), `ui::frame::show_map_tags`). **Assets → Tag library**
and Cmd+L show the sidebar (folded or docked) while the page in front stays;
with no level open it lists everything.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?, library?, level_tab?, drawer?, tags?}` sets the divider,
[sidebar](#the-tag-library-sidebar), World tool, drawer and [Scenario tags](#map-tags) filters. `chain.get`
answers them as `layout`, with `here_by: "user" | "kind"` saying who set the
share.

### The session and a safe start

The window keeps what a restart and the next start show in
`<data>/studio/session.json` (`App::restore_snapshot`, `app/restore.rs`).

| Piece | Behaviour |
|---|---|
| Write | At a clean close, to a temporary file in the same folder and then a rename, so a crash never leaves half a file |
| Last good copy | Each write first copies the readable `session.json` it replaces to `session.last-good.json` |
| Damaged file | A `session.json` that is not JSON is logged and the last good copy is read in its place |
| Run marker | `running.marker` (the process id) is written when a window run starts (`App::begin_run`) and removed at its clean close (`App::end_run`). A marker left by a process that is gone means the run did not end; one whose process is alive belongs to another Studio and is left alone |
| Ordinary start | The session is read and held, not applied: Home shows over the default layout and no game starts. **Continue** names what it reopens and checks it first (`App::continue_check`, `App::continue_session`); see [Home](home.md#home) |
| Safe start | After a run that did not end, Home also warns that the run did not end and offers **Start safe** (keep the defaults, drop the held session). The dropped session is kept as `session.before-safe-start.json`: while no session is held, Home offers **The session before Start safe** with **Reopen** (hold it again for Continue; its file goes, `App::reopen_before_safe_start`) and **Forget**. **Continue** is the restore: it shows what it brings back and is checked like any Continue (`App::restore_after_crash`). An agent reads the offer in `session.status` and answers it with `session.safe_start` ([agent API](agent-api/agent-api.md#sessionsafe_start)) |
| While held | The session on disk is not rewritten while it is held and the user has opened nothing else, so quitting from Home keeps it. Saving is never off otherwise: once the user opens a level, a package, the repository or a document, that is the session saved, and a safe start with nothing held or one the user moved on from is withdrawn (`App::settle_continue`) |

A start that names a document (`--map`, `--tool`, ...) opens in front of Home and
does not read the session; a `--restore` file (a restart) applies at once.

## Controls

Bar controls use one helper per kind. The standard specifies their colours, states and dimensions. [Studio design standards](design-standards.md)

| Kind | Meaning | Helper in `ui/controls.rs` |
|---|---|---|
| Breadcrumb, tab, segmented control | Follow the editor path, switch documents or choose a view | `breadcrumb`, `crumb_separator`, `document_tab`, `tab`, `segmented` |
| Action | Perform the named verb immediately | `ghost` on bars, `primary_action_off` for the scenario run command, `action` in forms |
| Menu | Open a list | `menu`, `status_menu`, `field_menu` for inspector values |
| Rich menu | A menu of commands, settings and options, each row with its icon, title, explainer and shortcut ([Menus](design-standards.md#menus)) | `rich_menu`, `rich_rows`, `rich_row`, `rich_tiles` |
| Menu bar | The menus of the global bar and of the World toolbar act as one bar: hover to switch, Left and Right to step ([Menus](design-standards.md#menus)) | `controls::Bar` (`ui/controls/menu_bar.rs`) |
| Picker | Open a dialog or placement chooser | `picker` |
| Status | Read the current state | `readout` |
| Toggle | Turn a setting on or off | `toggle`, `switch` |
| Tool | Select a viewport editing tool | `named_tool`, `tool` |

A label cut to fit ends in **…** (`controls::fit_text`), with the whole
text as its tooltip; the gate reads it as cut, not as a picker.

| Rule | |
|---|---|
| One lens | a segmented control of one option is not drawn (`controls::segmented`): a lone lens is no tab bar |
| Off actions | an action that cannot be done now is greyed with its reason in a one-line tooltip (`controls::action_off`), as **Duplicate** and **Delete** in the placement picker with nothing picked |
| Say it once | the map tab names the level. The Scenario tab names its job and Properties identifies the selection. A level's own node says `this level` without its origin `level` (`place_facts`) |
| World text | overlay text stays inside the picture and clears adjacent labels. Scale guides stack their labels with leader lines |
| Off options | a segmented option that cannot be picked is greyed and says why in a one-line tooltip (`segmented_off`, `Some(reason)` per option) |
| Row menus | a row with many commands has one **Filter v** or ellipsis menu, not a run of inline words: the field panel's filters are one **Filter** menu beside its search, and a list's commands one ellipsis menu on its hovered line ([tag-editing.md](tag-editing.md#lists-blocks)) |
| Names | fixed controls have distinct names. Breadcrumb labels come from the project and their position gives them context |
| Actions | keep commands out of navigation groups. The **Documents** overflow menu follows the document tabs; the Scenarios picker is in the bar's **Maps** ribbon |
| Global bar | **Maps**, **Modes** and **Assets** open command ribbons, one list each ([Menus](#menus)): Maps holds the levels, Modes the game types and map modes, Assets the library, the interface and the workbenches. **Live** shows the signed-in name and account controls. Package, Search and the game link follow. |
| Chain row | shares the document row. A hairline precedes the breadcrumbs when any are shown. The current breadcrumb is underlined |
| Document strip | the **Scenario** \| **Tags** switch, a divider, then the tag and tool tabs, with **Documents** if they overflow. **Scenario** is on the switch while a map is open; a click on it is the way back to the level from any tag |
| Bench header | view tabs, with a picker at narrow widths. A tag's title band groups name and actions, path and edit destination above its lenses ([tag-editing.md](tag-editing.md#the-tag-sheet)) |
| Drawer row | its tabs, the status read-out at the right and a blue strip across the bottom. Each tab shows its panel's mark (`controls::drawer::mark`): the open tab's glyph takes the accent and its label the Medium face, and its count is the same pill the panel's head shows ([Drawer panels](design-standards.md#drawer-panels)). The read-out is the current document's state only (`App::status_bar`): a line logged with another tab in front, or an information line older than 12 s, is left to the Console |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip (`controls::row_chip`, `check_chips`). The library with a class chosen and command-bar results of one kind leave it out; the Outliner's rows carry their tag as faint meta instead |
| Folded rows | unnamed placements of one tag are one row, `cooke_cutter_1x1 ×11` (`outliner::folds`); its chevron opens it to the numbered placements, and a click on it selects them all ([The Outliner](#the-outliner)) |

The UI gate and frame shots run `controls::check` and `controls::check_chips`.
They check that labelled chrome uses a control kind, follows that kind's
marks, and has a distinct name. Type chips must add information to their group.

The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its source and name (`here-h1-beavercreek`, `here-ce-3fa2-mymap`), as two games share names.

**Maps → Scenarios** (`chain_row::maps_popup`, opened by `ui/bar.rs` under the
Maps button) opens the level picker (`ui/chain_row.rs`), built from
`App::level_catalog` (`app/level_catalog.rs`). The VR workspace's scene
control opens the same picker (`chain_row::scene_popup`, `Use::Scene`): the
Halo 2 tab only, no import cards or shared maps, the chosen level marked, and
**Content stage** where **Close level** is.

```text
+-----------------------------------------------------------------------+
| [Search levels]   Halo 1   Halo 2   Halo 3   Content   Close level    |
|                                                                       |
| XBOX                                                                  |
| +-----------+                                                         |
| | + Import  |   a source detected and not yet imported                |
| +-----------+                                                         |
| XBOX · CAMPAIGN                                                       |
| +-----------+ +-----------+ +-----------+ +-----------+               |
| | picture   | | picture   | | picture   | | glyph     |               |
| | Armory    | | Cairo     | | Outskirts | | Metropolis|               |
| | 01a.map · | | 01b.map · | | 03a.map · | | 03b.map · |               |
| +-----------+ +-----------+ +-----------+ +-----------+               |
| XBOX · MULTIPLAYER      MAP PACK · MULTIPLAYER      PC                |
+-----------------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| Tabs | **Halo 1**, **Halo 2**, **Halo 3** and **Content**, in that order. A tab is drawn only when it has a card: a game's tab when one of its sources is detected or opened, **Content** when a package exists. One tab alone draws no bar. The open level's game is the tab the picker starts on |
| Groups | in a game's tab, each source's edition (**Xbox**, **Xbox 360**, **Map pack**, **Xbox DLC**, **Xbox 360 DLC**, **PC**, **Custom Edition**, in `level_sources::EDITIONS` order) then **Campaign**, **Multiplayer** and **Shared / UI** under it, as `Edition · Kind`. A source the user opened by hand that the disc folder does not hold lists as **Opened · Kind**. **Content** lists the packages under `<data>/maps` (yours, edits of disc maps and converted Halo 1 maps) |
| One row per level | a level is one card per game and file stem, however many sources hold it: the disc and its installed copy, the Map Pack and the disc, Halo PC and Custom Edition, a source opened by hand and the scanned one. The card opens the best source (installed, then the disc folder, then the opened map; a level Studio cannot read comes last), takes a picture from the others when its own has none, and its tooltip ends `also on: <editions>` (`Tab::merge_duplicates`, `level_catalog::judge`). Cmd+K lists the same one row per level (`app::commands::levels`, detail `also on: ...`), and Recent resolves a level opened from a folded source to the kept card. A package never folds into a disc map |
| Search | filters every tab by title, file name and a package's map and directory; a tab with no match is not drawn; Enter opens the first card shown |
| Cards | 168 pt wide, four to a line: the map's picture from its card (a package's `[package] image`) or its kind's tinted glyph, its name, then its file and kind. The open level or package has the accent border. A description is the card's tooltip |
| Source card | a source detected in the disc folder that is **not imported** (or out of date) is one card, **Import** (**Update**), whose click starts the install job (`Action::InstallContent`, as Home's). A source Studio opens (a Halo 2 disc, a Halo 1 Xbox disc, a Custom Edition folder, the Map Pack, DLC maps) lists its levels as well. A source Studio cannot read lists its levels dimmed once installed (the card's tooltip says why), and one nothing imports (Halo 2 PC maps) is one dimmed card saying so. A **Halo 3** level opens from the imported store (`app::store_levels`: the Halo 2 map the game builds for it, read-only in the sense that Save writes a new package); one the store lacks reads `import to open` and its click imports the disc, then opens it; while that runs it is dimmed and reads `importing` ([Halo 3 in Studio](../../games/h3/import.md#in-studio)) |
| Close level | closes the level and stands in Content |

The sources are the disc folder's (`app::content_sources`, Home's folder),
named by each game's finder through the registry
([Level sources](../../dev/multi-game.md#level-sources)); a level's name
comes from its game's cards once its source is the open one, else it
shows its file name, and its picture from its game's finder
(`Finder::picture`), else the open source's card, else the kind's glyph. Campaigns sort in play order, the rest by title.

A click on the open level goes back to its scenario; another card opens its
level (`Action::OpenContent`, `Action::SelectMap`, `Action::SelectHalo1Map`)
or its package (`Action::OpenPackageEntry`) and selects its scenario in the
tag tree.

A card's ID is its source and map (`here-ce-3fa2-mymap`; an opened
source's `here-h2-02_pier`), as two sources share names. The picker is as tall
as its cards need, up to 80 % of the window, then scrolls.

## Opening a level

The scenario viewport frames the open map and takes the full height of its pane.
The initial split gives it 75 percent of the editing width.

Select, Move and Rotate share one group of square icon buttons. Scale,
Add placement, Axes and Ground appear as space allows. **More** holds
the tools that do not fit, including the whole transform group when
necessary. Camera, View and More stay together on the right.
The menus at the right are rich menus ([Menus](design-standards.md#menus), `ui/toolbar.rs`,
`ui/layers.rs`):

| Menu | Holds |
|---|---|
| **Camera** | Frame scenario (Home) and Frame selection (F); the fly speed; the mode (Free, Follow player, Player's eyes, Game camera) as segments |
| **View** | Shading as segments; the layer presets; Block-out settings (construction grid, edges, scale guides, plan, grid step) while Block-out is on; X-ray, All labels and **Areas as in the game** (off draws hills, goals, territories and zones as simple outlines); then every layer as a switch row in its type's ink with its count, by group. Right-click a placement or volume layer to Solo it; a placement dragged onto a layer's row moves it there |
| **More** | Find and add (Find placements and BSPs in a narrow pane, Add placement, Add map text, New scenario tag), then the tools the strip had no room for under Block-out, Select and transform, Precision, Edit and View. A tool's row shows its state (its key, a switch, or its value); Snap, Tool options, Add placement, View, Camera and Brush open their lists over More |
| **Add placement** | a tile menu of the placeable kinds in their type glyphs; a refused kind fades with its reason |
| **Snap** and **Options** | switch rows for grid and angle snap with their steps; Options' nudge steps, handles, placing and display switches, slope limit and random turns |

**Walk here** or **Launch** plays the level ([editor-play.md](editor-play.md#walk-here-and-launch)). The session
menu in the global bar carries pause, resume and stop controls across tabs.

A multiplayer level with authored [camera points](cinematics.md#camera-points)
opens on the first point's pose (`cinematics::opening_camera`). The viewport
keeps the authored pose on resize and switches to free controls on camera input.
Other levels open on the play space (`Session::opening_bounds`,
`Camera::frame_play_clear`).

| | Opening a level | **Frame all**, **Frame scenario** (Home) |
|---|---|---|
| Bounds | the box the starting locations, netgame flags and netgame equipment mark (every placement when there are under 4 of those), less the 4 % at each end of each axis, padded 4 units across and 1 up and down: the rock, sky and backdrop round a level do not widen it | `Session::play_bounds`: the whole structure; the placements' box when it is over 2 times narrower |
| Fewer than 4 placements | the structure's vertices less the 1 % at each end of each axis | the placements' |
| Angle | 25 degrees down (the top of the picture is 5 degrees above the horizon, so the sky shows), looking along the shorter side turned 15 degrees: the longer side runs across the picture | yaw 45 degrees, 35 degrees down |
| Fill | the box's side corners to 1.5 of the half-width (past the edges), its height to the half-height, whichever first | its corners to 0.92 of the picture |
| Code | `App::fit_level_camera` | `App::frame_level_camera`, `camera::fit_bounds` |

Both fits use `Camera::fit_view`, which bisects the distance. The automatic
opening view first tries four sides at 25 and 37 degrees down, with eyes
capped at 10 units above the play bounds. It keeps the first view that shows
at least three quarters of the placements.

When structure hides the play space, `Camera::frame_play_interior` samples
eyes inside its bounds at several heights and beside clusters of placements.
Each eye looks across the level toward the in-bounds placements' centroid
with a 75-degree vertical field of view. The search ranks views by the
fraction of placements visible in the picture, with rays across each
marker's width to count partial visibility. For equal coverage it
favours pitches from 15 to 40 degrees down, closest to 25 degrees.

A candidate needs clearance around the eye and an unbroken ray to an
in-bounds placement in the picture. This connects the eye to playable air
even if the centroid lies inside a tower. Both faces of opaque structure
triangles block rays. A level without in-bounds placements uses the centre of
the bounds as its sightline target.

An interior view takes precedence when it matches or improves the best low
orbit's coverage. If neither search finds a usable view, the
camera tries steeper fitted orbits, then steps across surfaces towards the
centre. The last fallback starts above the placement nearest the centre.

The automatic opening view fits again when the structure arrives after the
placements and when the picture changes shape, until the camera is moved. Around the level the backdrop is the
map's fog colour when it has fog ([editor-scenario.md](editor-scenario.md),
"The map's sun and fog"). The
picture runs flush to the pane's left, right and bottom edges under a 34 pt
strip (8 pt in, 4 pt above and below its row).

**Find placements** or Cmd/Ctrl+F opens the searchable list of placements and
volumes over the viewport, in the menus' popup look. The BSP menu lists each
BSP as a rich row under **Switch BSP** (its clusters and faces, the open one
current) and **Draw BSP switch volume…**, then the area picker. Double-click
a BSP row or a surface to enter geometry editing.

**New tag…** in the tag library creates a tag source scoped to all maps.
**New scenario tag…** in the viewport’s **More** menu scopes it to the open Halo 2
map. **New screen tag…** in UI Screens offers screen groups for the main menu.
**New HUD tag…** offers HUD groups for the map open in the HUD editor. All four
open one New tag flow, prefilled from the page in front ([new-asset.md](new-asset.md#new-tag)). Studio writes a tag source
with schema defaults into the selected package and opens it through `App::go` (a
camera track starts from the default unit track: [camera-tracks.md](camera-tracks.md)).
Choose a package when no edit target is set. Add any required references and
assets in the package before building it into a map.

The Scenario home keeps the viewport beside the map's tools
(`ui/frame/level_panel.rs`, `app::level_tab::LevelTab`): each tool is a
panel of the side panel, on its rail at the viewport's right or left
([Docking](#docking)). Studio saves the last tool for
each level in the session.

| Part | Rule |
|---|---|
| Width | Tools take a quarter of the room, bounded to 340–420 points. On narrower windows the Outliner can shrink to 256 points including the tool rail. The viewport keeps 260 where space permits (`level_panel::width`) |
| Resize | Drag the divider. A share asked for (`chain.layout {here}`, the backtick key) replaces a dragged width |
| Kept | The session keeps the layout (`Frame::widths`, `app/restore.rs`); the layout's file keeps whether the tag sheet's aside is folded to its rail, the user's for every tag (`Frame::aside_folded`, `frame::aside_ini`); each tag tab keeps its own pane widths (`app/tag_view.rs`) |

| Tool | In the column |
|---|---|
| Outliner | The level's card, the filter, then the tree: **Level details**, then the placements by kind, volumes, block-out brushes and AI labels. Pick a row to select and frame it. **Properties** edits the selection below a grip ([The Outliner](#the-outliner)) |
| Environment | Time and weather, sky, lighting and bake ([light-lens.md](light-lens.md)) |
| Geometry | Structure areas by BSP, cluster and instance, face counts and the selected area's mesh tools |
| Playtests and Simulations | The test's start, its checks and results |
| Scripts | The map’s scripts in a central document with an outline and source |
| Cinematics | Cutscenes, timelines, camera points and playback. **Drafts** opens shot authoring |

The central document strip keeps the level available beside open tags.
Scripts and Cinematics use the document area. World returns to the level
outliner. **Devices** stays available on Home and displays the active
build status while you work.

Pick a tag in the [sidebar](#map-tags) to preview it beside the World.
Selecting a block-out brush or plan mark in the viewport
shows its properties in the column until the selection changes.

### The Outliner

The Outliner (`ui/outliner.rs`, the tree in `ui/outliner/tree.rs`, the
lines built by `ui.rs::placement_tree`) is one designed column: the
level's card, the filter, then one pane that scrolls. With something
selected, Properties take the lower part under a grip. The panel itself
never scrolls, so no two scrollbars stand side by side.

```text
 ▣ Regret                     5 BSPs · 93,509 faces
   You heard the lady. Locate the Prophet, take…
 [⌕ Filter placements                          ]
 ▸ ⌖  Level details               size, scripts, file
 ▾ ⛰  Scenery                                    312     ← pinned while its rows scroll
     ⛰  fleet01                cov_fleet_shi…_delta
   ▸ ⛰  cooke_cutter_1x1                         ×11
     ⛰  ancient_sculpture                       #295
 ▸ ⚔  Weapons                                  54   ◉
 ════════════════════ grip ═══════════════════════
 Properties ────────────────────────────────────────
 (the selection's fields, full width, scrolling here)
```

| Part | Rule |
|---|---|
| Card | Thumbnail, the name in bold, BSPs and faces, the description's first two lines (whole on hover). A narrow column drops the thumbnail |
| Filter | Matches names, tag paths, types, kind names and `#index`. Groups and folds with a hit open; a closed one stays closed until the words change. The matched words are marked in each row (`tree::match_ranges`, `drawer::Row::marks`) |
| Level details | The tree's first row. Size, dimensions, BSPs, faces, scripts and cinematics, each unit after its value (`204.0 MB`, `1200 x 1200 x 630 wu`); scenario path, checksum and game types under **File** |
| Rows | Every row is a `drawer::Row` ([Drawer panels](design-standards.md#drawer-panels)): one height, one indent step, the drawer's hover and selection. A group shows its glyph, name and count; a placement its kind glyph, its script name (else its type, dim, with `#index`) and its tag faint at the right, cut by `theme::fit_key` so the distinctive end shows. The whole tag path and team are on hover |
| Folds | Unnamed placements of one tag fold under one row with `×n` (`outliner::folds`); named ones keep their rows. The chevron opens a fold; a click selects all it holds |
| Pinned head | While a group's rows scroll, its head stays at the pane's top; a click closes the group (`tree::sticky`) |
| Keys | Up and Down move along the rows and select a placement; Right opens a fold or steps in; Left closes it or goes to its head (`tree::step`) |
| Eye | A group's eye shows or hides the kind in the World (`LayerId::Placement`, the volume layers, the block-out layer). Single placements have no eye or lock: the World hides by kind |
| Properties | The tree starts at 38 % above the grip. Allow five tree rows and 280 pt for Properties where possible. In a short panel the level card folds into **Level details** first, then the tree can shrink to three rows to leave six rows under the Properties heading (`outliner::split_height`) |
| Elsewhere | The placing options are the toolbar's **Options**; **Scatter** and **Launcher** are in the toolbar's **Add placement** list; **Modeling** is in the Place inspector and the Geometry tool |

Agent-API labels: a group is `{name}###block-{Kind}` (`Volumes###block-volumes`,
`###block-blockout`, `###block-ground`), a fold `###fold-{Kind}-{tag id}`, a
placement `{title}###{Kind}-{index}`, a volume `###volume-{i}`, a brush
`###brush-{id}`, a label `###label-{i}`; the tree's pane is
`##placement-hierarchy`, Properties `##outliner-properties`, the grip
`##outliner-split`, the details row `###outliner-level-details`. The
selection stays `app.session` (`Action::Select`, `SelectMany`,
`ToggleSelect`): a selection made in the World opens its group and fold
and scrolls its row into view.

### The tag library sidebar

The tag library is a fixed region at the window's left edge, from the page
strip down to the drawer, beside the document's pages and the tag tools
(`ui/frame/sidebar.rs`, state `frame.library` in `app/frame.rs`, region
`Region::Library` in `app/dock.rs`). On any other page it lies over the
page's left edge when it is asked. It is no tab and no page: showing it never
changes the page in front.

```text
+--------------------+-----------------+     +-+------------------------+
| Tag Explorer   v p |  the page in    |     |T| the page; the sidebar  |
| home refresh       |  front          |     |a| opens over its left    |
|  filter reveal new |                 |     |g| edge, a scrim past it  |
| [ search ]         |                 |     |s|                        |
| All tags | lockout |                 |     | |                        |
|  | Changed 2       |                 |     | |                        |
| tree ...           |                 |     | |                        |
| Tag Explorer | Art Bible             |     | |                        |
+--------------------+-----------------+     +-+------------------------+
  docked (window 1200 pt and over)            folded strip, 40 pt
```

What stands over the list is the same for every scope
(`ui/tag_explorer.rs`), drawn with the
[component kit](component-kit.md):

| Rule | Behaviour |
|---|---|
| Tools | **Show every tag** clears the search and the filters, **Refresh** reads the tags again, **What the list shows** is a menu (how the tags are arranged, the classes, and in All tags the origins and the levels), **Go to the open tag** opens its folders and scrolls to it, and **New tag** makes one beside the tag picked |
| Narrowed | A line over the list says what it is narrowed to and how many tags match, with **Show all**. Nothing narrowing it, there is no line |
| Width | 280 pt; a drag on the divider sets 220 to 420, a double-click gives 280 back (`library.width`, kept in the session) |
| Scope | Three tabs: **All tags** lists the library's tree (`ui/library.rs`), the open level's name lists its tags (`map_tags_tool`) and is off with no level open, and **Changed** lists the tags edited here or supplied by a package, with their number. The level's tab has the gold underline |
| Fold | The pin in the title, or **Hide** in its menu, folds the sidebar to its strip, a rail 40 pt wide like every rail ([Docked columns and stage corners](design-standards.md#docked-columns-and-stage-corners)). Click the Tags icon on the strip to open it |
| Narrow window | under 1200 pt the sidebar starts folded; a click on the strip opens it over the page, with a hairline and a scrim at its right edge. A click on the page, Escape or a tag opened folds it |
| Pages | the sidebar stands beside World, Scripts, Cinematics, a tag's tab, a document's editor and the tag tools (Textures, Strings, Fonts, Make, the Image editor, the Model editor and Clouds; `LinkPage::library_beside`). Every other page (Home, Games, Devices, Imports, the Engine pages, Pose, Extract, VR, the films, the packages, History, Shortcuts, New picture, Lightmaps) takes the whole width. Cmd+L or **Assets > Tag library** there opens the sidebar over the page's left edge, and a click on the page, Escape or a tag opened closes it. Home itself offers **Set up tag library** in a notice above its hero when there is no tag tree |
| Tag with no tab | a tag opened from the library with no level and no tab shows as the `tag` page, in the strip only while in front |

Every row is one line (`kit::row::Row`, 18 points): its class's icon
(`ui/tags/class.rs`), the tag's file name with its class as the extension
(`warthog.vehicle`), and its class code faint at the right. A folder has the
number of tags under it there. A changed tag has a `*` after its name, and a
tag that cannot be written is dim.

Every scope names a class from one table (`app/kinds.rs` `GROUP_WORDS`,
through `kinds::group_label`). A group code is normalised to lower case,
so `bipd`, `BIPD` and `bipd ` are one class: **Biped** on a folder in All
tags, **Bipeds** on a header in the level's, the code in the tooltip. A
class with no word shows its lower-case code. Search takes the code in any
case, the word or Guerilla's extension ([Tag browser](frame-content.md#tag-browser)).

Keys in the sidebar (`App::library_key`, `ui/library.rs`, `ui/sidebar_tags.rs`):

| Key | Does |
|---|---|
| Cmd+L | Shows the sidebar and focuses its search; over a page it does not stand beside. With focus in the sidebar it returns the keyboard to the page and leaves the sidebar open |
| Cmd+F | in the sidebar, takes the search |
| Tab | moves the keyboard's ring through the pane's parts; Left and Right fold and open a row |
| Up, Down | move the cursor through the rows |
| Enter | opens the row's tag in a kept tab; Alt+Enter opens its fields |
| Click, Down/Up to a row | opens the tag in the **preview** tab; the next click replaces it |
| Double-click | keeps the tab |
| Escape | folds the overlay: of a narrow window, or one over a page the sidebar does not stand beside |
| Cmd+W | closes an unpinned page in front and leaves the sidebar alone |

`shell.open {page: "tags"}` focuses the current scope. `shell.panel {panel: "library" | "tags-home" | "repository"}` shows the sidebar on All tags, `scenario-tags` and `map-tags` on the open level's (`REFUSED` with no level open); the page in front stays and the answer carries `library: {open, width, scope, overlay}`. `chain.layout {library}` and `layout.set {library_open, library_width}` set it ([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

### Map tags

The sidebar's level scope lists every tag the open map holds
including the scenario tag (`ui/sidebar_tags.rs` `map_tags_tool`,
`app/map_tags.rs`).

```text
 home  refresh  filter  reveal  new
[ Search Tag Explorer                             ]
 All tags | 05b_deltatowers | Changed 1
┌ one scroll ─────────────────────────────────────┐
│ Recent                                          │
│    ◆ battle_rifle.weapon                   weap │
│ Edited  1                                       │
│    ◆ delta_sky.sky *                        sky │
│ This level                                      │
│    ◆ 05b_deltatowers.scenario              scnr │
│ ›  ◆ Weapons                                 14 │
│ ⌄  ◆ Vehicles                                 6 │
│       ◆ ghost.vehicle                    310 KB │
│ All types  58                                   │
│ ›  ◆ Bitmaps                              1,019 │
└─────────────────────────────────────────────────┘
```

| Part | Behaviour |
|---|---|
| Arrangement | **By class**, **By folder**, **Related** or **Similar** (`map_tags::Arrange`), in the filter's menu. The classes, words and Find uses apply to all four |
| List | One scroll region, every line one row high, drawn by one clipper; no group scrolls on its own |
| Classes | The filter's menu lists the classes the map holds, Weapon, Vehicle, Biped, Bitmap and Model first, then the rest in `map_tags::CLASSES` order. Any number may be on, and the menu stays open while they are picked; none on is **All classes**. The filter tool is lit while a class or Find uses narrows the list |
| Type, at first | With no words, class or Find uses: **Recent** (the last five tags picked, `App::saved_tags`), **Edited** (the tags changed in this session, `TagDoc::is_changed`), **This level** (the scenario, structure and sky tags one by one, then the Weapons, Vehicles and Bipeds groups folded), then **All types**, every other group folded, in name order (`sidebar_tags.rs` `lines`) |
| Type, narrowed | Words, a class or Find uses list every group with a match, in name order. Words open every group with a match; one shut under them opens again when the words change. A lone group opens |
| Group | Folded until opened. Its header has the arrow, the class's icon, the plural name and the count; its tooltip gives the code and the group's total size. Every group the definitions or Guerilla's extensions know has one word in `kinds::group_word` (**Planar fog**, **Light volume**, **Breakable surface**), matched whatever case the map stored; a group with no word shows its lower-case code (`group_title`). Its rows stand one level in, each with its size |
| Mixed rows | A row of **Recent**, **Edited** or **This level** has its class code at the right |
| Path | The tags' folders as a collapsible tree with a count on each (`ui/tag_tree.rs`). Words keep only the matching tags: every folder on a match's path opens and a folder with no match is gone. One shut under the words opens again when they change, and clearing them gives back the folders open before (`tag_tree::Folds`).
| Related | **Uses** and **Used by** of the anchor, direct references only, each with the field that holds it (`map_tags::neighbors::related`) |
| Similar | Up to 100 tags of the anchor's type that share name words, folders or dependencies, best first, each with why (`neighbors::similar`). Never the anchor. A word or dependency held by most of the type is not counted |
| Anchor | The tag Related and Similar list. Coming from Type or Path it is the active tag (in front, else on the chain, else the one being edited, else last clicked). It stays while neighbours are opened; **Centre on** the active tag, or **Show Related/Similar to this** on a row's menu, moves it |
| Filter | Every word is in the tag's path (either slash) or names its type (group code in any case, its word or Guerilla's file extension). While words filter, each group leads with exact names, then name prefixes, then name parts, then folder matches |
| Count | While the list is narrowed the line over it says how many of the map's tags show (`map_tags::count_text`), and under Find uses which tag they use |
| Row | The file name, then at the right the first of: **uses it** or **used by it** against the tag hovered; in Related and Similar, why the tag is listed; the game a converted tag came from (`h3`); its size or class code. A tag changed in this session or by a package has a `*`. A read-only tag's name is dim. Hover shows the [tag hover card](#tag-hover-card) with the full path, type, size, how it is changed and how far the tag reaches (**This scenario only**, **shared by 4 maps**) |
| Hover | The rows that use the tag and the rows it uses say so, and its placements are outlined in the viewport |
| Click | Selects the tag and opens its [preview tab](#opening-tags) beside the World. Enter or a double-click keeps the tab and folds a narrow overlay. Alt+Enter opens Tag data |
| Editor | The tag's tab holds the editor and links. Edits to the open map appear in the World |
| Drag | Onto a reference field, a list's bar, the viewport or a palette ([studio-redesign.md](studio-redesign.md#drag-and-drop)) |
| Right-click | **Open in a tab**, **Copy path**, **Open in Tags** (All tags at the tag), **Find uses**, **Show Related to this**, **Show Similar to this**. The Menu key or Shift+F10 opens it for the row with the ring |
| Find uses | Lists only the tags that reach the tag (`tag_api::uses`) and outlines the placements that use it in the viewport. **Show all** ends it |
| Selection | The tags of the placements selected in the view have the grey selected fill, and their groups open. The tag in front has the blue one while the pane has the keyboard |

`chain.layout {library: {open: true, scope: "scenario"}, tags}` shows the
sidebar, sets the filters and returns the groups
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

### Tag hover card

Use `h1` or `h3` at the start of a search in Scenario tags or the Library
to inspect a converted store. Pick a donor level and check the dependency
list against the open map before writing a take. A blocker prevents the
write. The picker for an existing reference lists tags available in the
current map.

The Scenario tags list, the tag tree and its search results, and
reference fields share one card (`ui/tag_preview.rs` `Card`). A row calls
`preview::offer` (or `offer_keyboard` for a list's own cursor) and the command
bar's draw, which runs after the windows each frame, shows it beside the row. It
takes no focus or clicks.

| When | The card shows |
|---|---|
| At once | Name, type, game, literal path, then where it is in one line (`tag_preview::place_line`): how many maps hold it and whether the shown map, the one the scope chip names, is one (`In 32 maps, not 00a_introduction`); for a picture or a sound, its slot at its final size with a skeleton in it ([Preview slots](design-standards.md#preview-slots)) |
| After 0.27 s (`PEEK_DELAY`) | The draft bitmap or a framed model, fitted in a 320 by 240 slot, or the waveform in a 56 pt band (its length and `Space plays`), fading in over the skeleton a frame after the delay; a tinted decal or a particle render for `effe` and `prt3`. A shader or legacy particle can show a labelled source bitmap |
| Space on a sound | Plays or stops it (and does not peek). Leaving the row stops it. Space typed into a search box does not audition |
| Mouse button down, or Esc | No card |

A preview needs the tag in the shown map. A tag the shown map lacks says
`Open the tag to preview it` (`tag_preview::OPEN_TO_PREVIEW`): opening it
shows one of its maps.
### Opening tags

A tag of the open map opens in a document tab (`app/shell.rs`), as in
VS Code:

| Gesture | Tab |
|---|---|
| Click in either scope of the tag library or on a Links row | The **preview** tab: its name faint with a dotted rule; the next preview takes its place (`App::frame.tab_open`, `Tabs::open_tag`) |
| Enter on a tag row, double-click, **Pin** on the tab's menu, a double-click on the tab, an edit of the tag | The tab is kept: the next preview opens a tab of its own (`App::pin_doc`) |
| Cmd/Ctrl-click, middle-click (a list row, a Links row, a reference's **Open**) | A kept tab just after the front one; the front stays (`App::open_tag_beside`, `Action::OpenTagBeside`) |

A document tab's right-click menu opens under the tab
(`ui/document_tabs/tab_menu.rs`), each row with its key:

| Group | Rows |
|---|---|
| Close | **Close** ⌘W, **Close others** ⌥⌘W, **Close to the right**, **Close saved**: a batch close takes only saved documents and never the map's tab (`App::batch_close`), so it asks nothing |
| History | **Reopen closed tab** ⇧⌘T: the tag tab closed last (`App::reopen_closed`) |
| Tag | **Copy path** (`path.group`), **Reveal in Tags** |
| Keep | **Pin** keeps a preview tab; **Unpin** lets the next preview replace it (`App::unpin_doc`) |

Go > Tabs has **Close others** and **Reopen closed tab** with the same
keys.

Several tags open as several tabs. A tag's tab carries its type glyph and its
scope chip, **This scenario** or **All scenarios** (`App::tab_scope`), the scope its
bench edits with ([tag-editing.md](tag-editing.md#the-tag-sheet)). `shell.tabs`
answers `preview` and `scope` per tag tab, and `shell.open {tag, preview}`
opens a tag in the preview tab ([agent-api.md](agent-api/agent-api.md)).

Every open that puts a tag in front (a Browser row, Go to, `shell.open`,
**Open as Tag data**) brings the Bench to it as a tab click does
(`App::bench_follows`): the selected tab, the header and the work area
name one document. A link already on the tag (one a row or reference
hopped to) is kept; Open as Tag data sets its tab to Tag data, whatever tab
an earlier visit left.

Raw Halo 1 maps open as read-only references. Their tabs list the source
placements and assets available for that job. Shared bitmap data and BSPs
without editable geometry expose their tag fields.

The viewport status line shows the pointer's world hit, camera coordinates,
fly speed, selection count and viewport dimensions. An absent hit shows a dash.
Narrow viewports omit whole fields. Hover over the line for all readings.

Open **BSPs → Draw BSP switch volume…** and draw the trigger in the viewport.
In the selected volume's Inspector, use **Link BSPs** to choose the source
and destination in scenario order.

Adding the link is one undo step. See
[trigger volumes](editor-scenario.md) and
[`volume.link_bsp`](agent-api/agent-api-pairing.md).

## Surfaces and controls

In [frame-content.md](frame-content.md#surfaces-and-controls).

## Content

In [frame-content.md](frame-content.md#content).

### Ribbons

In [frame-content.md](frame-content.md#ribbons).

### Drawer

In [frame-content.md](frame-content.md#drawer).

### Tag browser

In [frame-content.md](frame-content.md#tag-browser).

## Types and destinations

In [frame-content.md](frame-content.md#types-and-destinations).

## The chip

In [frame-content.md](frame-content.md#the-chip).

## The chain

In [frame-content.md](frame-content.md#the-chain).

## Peek and edit strip

In [frame-content.md](frame-content.md#peek-and-edit-strip).

## Keys

In [frame-content.md](frame-content.md#keys).

## Command bar

In [frame-content.md](frame-content.md#command-bar).

## The test, read-only

In [frame-content.md](frame-content.md#the-test-read-only).

## Scoped patches

In [frame-content.md](frame-content.md#scoped-patches).

## The package stack

In [frame-content.md](frame-content.md#the-package-stack).

## One World

In [frame-world.md](frame-world.md#one-world).

## The game (Engine bench)

In [frame-world.md](frame-world.md#the-game-engine-bench).
