# The frame: Content, Chain, Bench

The [Start Page](home.md#home) stays pinned first in the strip. Studio opens there on
an ordinary launch. From it you can open a level, start a scenario,
continue a session or open Devices, Packages, Game content or Games.

**Games** is its own tab: it shows the disc folder's sources by game, installs them and opens their maps ([home.md](home.md)), or starts a new map from a starter; **File > Games** opens it. **View > Start page** (Cmd+1) brings it forward while the map and its edits remain open.

Four rows stand over every page and one under it (`ui/shell/`). Between them
is the document in front, a [screen](screens.md) or an old page of
`ui/frame.rs`, with its [panes](#docking) round it.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the tag library holds: the tags of every map |
| Package | a group of changes you want to release; saves go to the working package ([Saves to](#saves-to)) |
| Tag | one file of the tree, by path and type |
| Scenario | a level's `scnr` tag, the root of the level |
| Resources | cache data that no tag owns |

## The window

```text
 +---------------------------------------------------------------------------+
 | (i) coagulation* - ick                         [ Search or run anything ] |  title
 | FILE EDIT VIEW LEVEL TAG GAME ANIMATE TOOLS WINDOW HELP                   |  menus
 | <- v ->  New v Open Save Save all | Undo Redo | > v || [] () # [Unsorted v] |  toolbar
 +------------+-------------------------------------------------+------------+
 | Level    v | Start| coagulation* | warthog.vehicle x       v | Properties |  documents
 |            +=================================================+            |
 |            |                                                 |            |
 |  a pane    |               the document in front             |  a pane    |
 |            |                                                 |            |
 | Level Lib  +-------------------------------------------------+ Prop. More |  panes' tabs
 +------------+-------------------------------------------------+------------+
 | Problems 3   Output   Changes   Review   Console   Chat                   |  put away
 | Ready                         Bake lightmaps 42%   2 errors   No live view|  status
 +---------------------------------------------------------------------------+
```

| Row | Code | Holds |
|---|---|---|
| Title | `ui/shell/chrome.rs` | the product's mark, the front document's name (`*` after it while it has unsaved work) and the find box, which opens the [command pane](#command-pane). On macOS the row is the window's own title bar: the system's lights stand at its left, a drag moves the window and a double press fills the screen |
| Menus | `ui/native_menu.rs` | every command ([Menus](#menus)). macOS shows the same menus in the system's menu bar too |
| Toolbar | `ui/shell/toolbar.rs` | history, files, undo, the game, what waits on you, the package ([The toolbar](#the-toolbar)) |
| Documents | `ui/shell/doc_tabs.rs` | one tab for each open page and document, over the document and no wider ([Documents](#documents)) |
| Panes | `ui/shell/docks.rs` | what stands round the document: a title each, tabs at the foot of a place with more than one, and at the window's edge the words of those put away ([Docking](#docking)) |
| Status | `ui/shell/foot.rs` | what the next press does, then the work running, the newest unseen error, the screen's own cells and the game ([The status bar](#the-status-bar)) |

The **Window** menu ends with the panes of the page in front, ticked while
they show. **View > Layout** has **Lock layout**, which keeps every pane where
it is and as wide as it is, and **Reset layout**. Its other rows and
**View > Panels** are for the side panel of a page with no screen yet
([The World's dock](#the-worlds-dock)).

### Where each kind of item goes

Each kind of item has one place, and none is listed in two (a test in
`headless.rs`):

| Item | Place |
|---|---|
| Commands | the menus; the ones used all the time are on the toolbar too, as the same command |
| Open maps and documents (a tag, a script, a package), and the link pages (Session, Rendering, Objects, Devices, Imports, VR, Captures, Packages, Strings, Fonts) | the document tabs: the link pages first, then the documents, each in open order |
| Documents that do not fit | the list at the end of the tabs, which names every open one; no tab is drawn past the window's edge |
| Where you have been | the list beside **Back** ([The chain](#the-chain)) |
| Work running, a device build among it | the status bar |
| The running game | the status bar's last cell: a press opens its session menu |
| The Live account | **Tools > Live account** |
| A World tool with no screen of its own | its icon on the side panel's rail ([The World's dock](#the-worlds-dock)) |
| The Inspector | the side panel, while no World tool is in front |
| The viewport's own controls | the bar and the strip of the World's screen |

### The toolbar

| Tool | Does |
|---|---|
| Back, Forward | step along the [chain](#the-chain). The arrow beside Back lists every place on it, the one you are at marked, and **Clear history** |
| New | a new scenario; the arrow lists File > New |
| Open | the level picker ([Opening a level](#opening-a-level)) |
| Save, Save all | the document in front, or every one with unsaved work |
| Undo, Redo | as the Edit menu, naming the edit |
| Play | plays the open level, and is lit and says **Playing** while the game has the pointer and keys. Its arrow lists the ways to play, and the box after it what you play as |
| Pause, Stop, Restart | the running game |
| Rebuild the game | builds `h2` from your source and starts the game again on it (⌘B); lit while it builds, when a press stops the build. **Before and after** stands beside it once a build has run ([engine-loop.md](engine-loop.md)). It is there while the last game's `h2` came from a cargo target directory |
| What waits on you | a restart or a reload that has to be asked for, as buttons with its words |
| Saves to | the working package ([Saves to](#saves-to)) |

A tool, its menu row and its key are one command of the catalogue, so they
are off for the same reason, which the tooltip gives.

### Saves to

A package is a group of changes you want to release. The box at the
toolbar's right names the **working package**, the one every Save goes to
(`ui/package_bar.rs`, counts from `app/changes.rs`):

```text
 [ Reach BR                 v ]
 +----------------------------+
 | o Reach BR                 |
 |   Unsorted                 |
 |   Lockout night            |
 |   All packages...          |
 | -------------------------- |
 |   New package...           |
 |   Save to                > |
 |   Open Changes             |
 +----------------------------+
```

| Part | What it is |
|---|---|
| The name | The working package's display name. The tooltip gives its ID, its changes (each patch, and each item no patch lowers to) and where the unsaved edits go at the next Save: `3 unsaved edits → Reach BR` |
| Amber | Saves go to Unsorted and it holds changes |
| The first rows | The working package (marked), **Unsorted** and the five packages written last; a row's tooltip says `<n> changes · v<release>` |
| **All packages...**, **Open Changes** | The [Changes page](changes-page.md) on the working package: every local package and its rows, the shown package's History, and the stack with its switches and load order |
| **New package...** | Names a package and makes it the working one |
| **Save to** | Lists the other packages: one Save of every unsaved edit there, the working package left as it is (`App::save_all_to`). Off while nothing is unsaved |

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

### The status bar

The bar is the accent blue, orange while the game has the pointer and keys,
and grey with nothing open. From the left:

| Cell | Says |
|---|---|
| The hint | the newest message, else what the pointer is over, else what the next press does (a screen's `status`), else **Ready**; while you play, the level and what you play as |
| Work | the first running task, its share and `and n more`; the tooltip lists them all. A press goes to where it shows itself. A level opening has **Cancel** beside it ([activity.md](activity.md)) |
| An error | the newest one nobody has seen; a press opens the Console, the cross puts it away |
| The screen's own | what the screen in front reports ([screens.md](screens.md)) |
| Nothing open | with no level, tag or package open |
| The game | the link to the running game; a press opens its session menu |

### Menus

Every command is one row of the command catalogue
(`app/commands/catalogue.rs`): its id, its one label, a one-line
explanation, its key from the shortcut table (`app/shortcuts.rs`), when it
applies and why not, and its one place. The menus, the toolbar, the command
bar (Cmd+K) and `shell.menus` all read it, so a command has the same label,
key and reason everywhere.

```
catalogue ──► the window's menus, and the system's on macOS
    │     ──► the toolbar's tools
    │     ──► command pane rows (place · explanation or reason)
    └─────► shell.menus / shell.menu
```

| Menu | Holds |
|---|---|
| The product's (macOS only) | About, Hide, Hide Others, Show All, Quit. In the window About is in Help and Quit in File |
| File | New ▸ (scenario, scenario from mesh, picture), Open ▸ (disc or map, maps folder, package), Games, Imports..., Save, Save all, Close scenario, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, Command pane..., the two write rules. Edit follows the panel with the keys |
| View | Back, Forward, Start page (Cmd+1), World, Frame scenario, Frame selection, Snapping ▸, Halo 1 overlay, Sky and air, Review, Chat, Layout ▸ (Lock layout, Side panel, Side panel on the other edge, Reset layout), Panels ▸ (the side panel's) |
| Level | Scenarios (⇧⌘O), Scripts (⌥⌘S), Cinematics (⌥⌘C), Lightmaps (⌥⌘L), Forge (⇧F), Block-out (⇧B), then the World's tools as its strip has them: Select (Q), Move (G), Rotate (R), Size (S), Along its own axes (⌥X); Place (A), Path (P), Volume (V); Ground (T), Paint (B), Water (W), Sky and air (K), Light (L). A tool's row takes it in hand and brings World forward |
| Tag | Tag library, Clear tag filters, Extract, Strings, Fonts, UI screens, HUD |
| Game | Play, Stop, Pause, Resume, Step, Edit, Preview in game, Game types ▸ (Game types, Skulls, Campaigns, Firefight, Siege, Rules script, Playlists for a Live admin and their files), the game switches, Start the game ▸, Pending edits, Inspect ▸ (Session, Rendering, Objects, Physics, Profiler, VR) |
| Animate | Pose, New cinematic, Cinematic drafts, Captures (Theater's clips are inside it) |
| Tools | Check, Devices, Live account, Component kit |
| Window | Next and Previous tab, Close page, Close others, Reopen closed tab, Minimize, Zoom, Bring All to Front, then the panes of the page in front, each with its key (⌥1 to ⌥4). A row shows its pane and goes to it, or closes one that shows |
| Help | Keyboard shortcuts |

F10 opens the first menu. With one open, the pointer over another title or
Left and Right move to that one, and a title's underlined letter picks it.

The old ids `game-variants` and `clips` name Game types and Captures
(`catalogue::RENAMED`). Tests in `catalogue.rs` hold that no id
sits in two menus, no key is bound twice, and every id the menus had
before resolves to one place.

### Documents

The tabs over the document (`ui/shell/doc_tabs.rs`) are Start, the open level,
its Scripts and Cinematics once they have been opened, the link pages and the
documents, in the order of [Pages and focus](#pages-and-focus). **World** is
the level's tab and carries its name. The tabs are as wide as the document,
between the panes at its sides, on a line of the accent that the front tab
joins.

| Part | Shows |
|---|---|
| Icon and name | what the document is; tabs of one name are told apart by the nearest part of their key |
| `*` | unsaved work |
| Pin | turned on its side for the preview tab: a press keeps it ([Opening tags](#opening-tags)) |
| Cross | closes the tab, asking about its edits. Start and the level have none |
| Tooltip | where a tag's edits land (one map, or every map that uses it), and what is unsaved |
| The arrow at the end | every open document, the hidden ones among them |

### Pages and focus

The window shows one page at a time. One description names it
(`app/shell/view.rs`): `ui/frame.rs` draws the body it names,
`ui/shell/doc_tabs.rs` lights its tab, and `shell.tabs` answers it under
`frame`.

```
app state ──► App::front_page ──► App::page_body ──► ui/frame.rs draws it
                    │
                    ├──► ui/shell/doc_tabs.rs lights its tab
                    └──► shell.tabs {frame}
```

`App::front_page` takes the first that holds:

| # | When | Page |
|---|---|---|
| 1 | the chain is on a link page's link | that link page, Start (`home`) among them |
| 2 | a library tag is open with no tab and no level | Tag, a page of its own that shows only while in front |
| 3 | the map's tab is in front, or none with a level open | World, or Scripts or Cinematics while the level's tools are in front on that tab |
| 4 | another tab is in front | that document |
| 5 | nothing else is open | Start |

The Start Page is a permanent link page (`LinkPage::Home`). **View > Start
page** (Cmd+1) brings it forward.
The rows over the page and the foot stay in place. Opening a level, a
package or a file brings it in front of the Start Page.

| Page | Key | Body it draws |
|---|---|---|
| Start | `home` | its own page (`page:home`, `ui::screens::start`): the last level and those before it, the ways in, and [what needs an answer](home.md#needs-attention) |
| World | `world` | the dock. Pinned after Start while a level is open. The map's tab is this page |
| Scripts, Cinematics | `scripts:<map>`, `cinematics:<map>` (`scripts`, `cinematics` for the open level) | their own body. They are the open level's: another level's key is refused. Each has a tab from the first time it is opened until it is closed or its level is (`Tabs::level`, `App::close_level_page`) |
| Session, Rendering, Objects | `session`, `rendering`, `objects` | its own page (`page:<key>`): `ui::engine_session`, `ui::engine_rendering`, `ui::engine_objects` |
| Devices | `devices` | its own page (`page:devices`): device builds |
| Games | `games` | its own page (`page:games`): the disc folder's sources by game and the package lists, a source list beside the picked source ([home.md](home.md#the-games-page)) |
| Imports | `imports` | its own page (`page:imports`): the Halo 1, Halo 3 and Campaign Evolved conversions, the maps on the left and the picked map beside them ([imports.md](imports.md)) |
| Bots and training | `training` | its own page (`page:training`): [a clanker's training](design/training.md), and the open level's matches and superbounces |
| Pose | `pose` | its own page (`page:pose`): the [Rig](design/rig.md) screen |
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
`pkg:`, `text:`, `font:`, `pose:`, which the menus, `pose.open` and
`shell.open` open, and the tools' `tool:<key>`. The inspector shows a game face
(`game:face/...`) on the Bench of the page in front.

Start is always in the strip. Each other link page joins the strip the
first time its link comes to the front (`App::sync_pages`). Selecting
its tab returns to the link it was left on.

Middle-click or **Close page** removes an unpinned link page. When it
was in front, Studio shows the front document, then the newest remaining
link page, then Start (`App::close_link_page`). Closing the last tag or
tool tab with no level open also returns to Start.

Link pages draw outside the dock. The Inspect pages, Devices, Imports,
Pose, Extract and the tool pages draw their own page. The others use
the full-width Bench.

**Opening a page.** Every page opens one way, by its key
(`App::open_page`, run as `Action::OpenPage`): the menus'
rows, the tabs and `shell.open {page}`. There is one
of each page; opening one that is open brings it forward.

| Menu row | Key | With nothing to show |
|---|---|---|
| Game > Session, Rendering, Objects | `session`, `rendering`, `objects` | no game paired: the page says how to start or connect one (`ui::engine_page::offline`) |
| Game > VR | `vr` | no headset: the VR page's own state |
| Tag > UI screens, HUD | `ui`, `hud` | no screen or HUD: the tab opens empty (`Tabs::hold`) and stays until it is closed |
| Tools > Devices | `devices` | no device: the Devices panel says what is missing |
| File > Imports... | `imports` | no disc folder or store: its list says the folder and the store hold no maps |
| Animate > Pose | `pose` | with no map the page offers **Open the Start page**, with no character the list of them (`ui::screens::rig`) |
| Tag > Extract | `extract` | no map in front: the list says there is nothing to extract |
| Tag > Tag library | `tags` | shows the sidebar and focuses its search; the front page stays. Indexing or empty, the sidebar says so. On a page the sidebar does not stand beside (Games, Devices...) it opens over the page's left edge; Start has it as a pane until it is closed |
| Tag > Strings, Fonts; Animate > Captures | `strings`, `fonts`, `films` | their own empty states |
| Game > Game types > Skulls, Campaigns, Rules script, Playlists (a Live admin's; also under Tools > Live account) | `skulls`, `campaigns`, `playlists`, `rules` | the tab opens empty and stays until it is closed |
| Game > Game types > Game types | `game-content` | Game content, every row |
| Help > Keyboard shortcuts (Cmd+/) | `shortcuts` | every key, found by command, keys or place, with the places in a pane at the left; Cmd+/ again, Escape or Close closes it |

`world`, `scripts` and `cinematics` open the same way, as `home` does as a link page; World,
Scripts and Cinematics need a level (refused without one). The old open
actions are the same opens: `OpenEngineVr` is `vr`, `OpenText` `strings`,
`OpenFonts` `fonts`.

The strip, in order: World (while a level is open), its Scripts and
Cinematics if they are open, Tags, the link pages in the order they opened,
then the other tabs (`App::strip_pages`). The switch draws the same order. Tabs of
one name are told apart by the nearest part of their key that differs
(`kit · test` beside `kit · other`, `told_apart` in
`app/shell.rs`).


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
the unpinned page in front, Scripts and Cinematics among them, as **Close
page** does (`App::close_front_page`),
Alt+Cmd+W closes the other saved documents and Shift+Cmd+T reopens the
tag tab closed last. They are the catalogue's **Window** commands (Next
tab, Previous tab, Close page, Close others, Reopen closed tab;
`catalogue::keyed`), so the key and the menu row are one command.

**Save and Undo follow the page in front.** File > Save and Cmd+S save
the visible page's document (`App::visible_doc`, `App::save_action`):
the tab in front, the map for World, Scripts and Cinematics. Strings
saves the drafts of the map, language and package it lists
(`Action::SaveStrings`; its **Save all** writes the rest), and Fonts
saves the open font as its header's Save does (`Action::SaveFont`);
Start and the other link pages have no Save, and the menu says so.
With a font open, Undo and Redo on Fonts step the font alone
(`EditOwner::Font`). Undo and Redo on Start or another link page take no
step from the editor hidden behind it in place: the editor comes
forward first, then the step runs (`App::edit_run`).

A tab's key stays the same for the tab's whole life (`App::doc_key`):

| Tab | Key |
|---|---|
| The map | `world` |
| A material of our own | `material:<number>`, its number in `shader.graph.list` |
| A tool's document | its tool id: `playlists`, `ui`, `hud`, `voice`, `skulls`, `campaigns`, `game-content`, `forge`, `package` |
| The game type page | `game-type:<game type>` while a game type is open, else `rules` |
| A tag | `tag:<map>:<group>:<path>`, the map it was opened on |
| A package item shown from its source | `source:<item id>`, so two packages' items of one name are two keys |

The tab store keeps the order tabs were last in front (`Tabs::history`):

| Event | Front |
|---|---|
| A tab comes to the front | it is the most recently used; a tab opened twice is one tab, in the history once |
| An action opens a tool's document | its tab comes to the front; Start gives way to it |
| A level lands after another page came to the front | its tab opens behind that page (`Tabs::opening`, the page in front once its open started) |
| The front tab closes | the most recently used tab left open, then World; with neither, Start |
| A tab behind the front closes | the front stays |
| A tab closes while Start is in front | Start stays |
| Close Start | Start stays pinned first and the front page stays in place |
| The unsaved-changes prompt is cancelled | nothing changes, the history included |

**Closing.** Start and World have no close button. Middle-click, the cross
and **Close page** close the others (`ui/shell/doc_tabs.rs`).
**File > Close scenario** closes the level after checking for unsaved
edits. Agents close the scenario with `shell.close {doc: "map"}`.

`shell.close {doc: "scripts"}` and `"cinematics"` close those tabs of the open
level. Closing `home` or `world` through `shell.close` is refused. A chain
close that would drop Start is also refused (`chain.close`).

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
| Clouds | `clouds` | the Sky tool's Clouds band, a double-click on the clouds | `environment.clouds_editor` |
| Keyboard shortcuts | `shortcuts` | Help > Keyboard shortcuts, Cmd+/ | none |
| New picture | `new-asset` | File > New > New picture..., File > New, the command pane, `asset.new.open` | `new_asset.form.open` |
| Generate lightmaps | `generate-lightmaps` | the Light tool's **Bake several levels** | `light_bake.dialog.open` |
| Component kit | `kit` | Tools > Component kit | none |
| Bots and training | `training` | Tools > Bots and training, `train.*`; Engine simulations opens its Superbounce view | none |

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

Round the document of every page there are four places for panes
(`ui/shell/docks.rs` draws them, `ui/shell/places.rs` has the rectangles,
`app/panes.rs` keeps them). Nothing floats, and there are no layout presets.

```text
+-------+------------------------------+-------+
| left  | the document's tabs          | right |
|       +------------------------------+       |
|       | the document                 +-------+
|       |                              | below |
|       +------------------------------+       |
|       | foot                         |       |
+-------+------------------------------+-------+
| the words of the panes put away              |
+----------------------------------------------+
```

| Whose panes | Which | Move |
|---|---|---|
| The screen's | what its [`panes`](screens.md#the-trait) lists | to any place |
| Several screens' | Level, Library, Package ([screens.md](screens.md#panes-several-screens-have)) | to any place |
| The window's own | Problems, Output, Changes, Review, Console, Chat ([The panes at the foot](frame-content.md#the-panes-at-the-foot)) | they stay at the foot of every page, and one closed is closed on all |

Panes of one place share it as tabs at its foot. A place with no open pane
takes no room, and the document takes it.

| To | Do |
|---|---|
| Size a place | drag the gap beside it; a double click gives it its usual size back |
| Move a pane | drag it by its title: a guide shows the sides it can dock at, and the place lights before you let go. Its menu has the same places |
| Fill the window with it | double click its title, or **Fill the window**; the same again puts it back, and so does going to another part of the page |
| Put it away | the pin, or **Hide**: every pane of its place goes to the window's edge, as words over bars |
| Look at one put away | press its word: it slides out over the page. Escape, or a press elsewhere, sends it back. The pin keeps it open |
| Close it | the cross. The **Window** menu brings it back where it was |

One part of the page has the keyboard (`ui/shell/focus.rs`). A pane that has
it has a title of the accent, and every other title is grey; the front
document's tab is grey while a pane has it. A menu open over a part leaves
that part as it was.

| Key | Goes to |
|---|---|
| ⌥1 to ⌥4 | the first to the fourth place with a pane docked: left, right, below, foot |
| ⌥0, Escape | the document |
| ⌥F6, ⇧⌥F6 | the next part, or the one before |

The arrow keys are a pane's rows' as soon as it has the keyboard; in the
World's document they stay the camera's.

Each screen keeps its own arrangement (`Panes`, in the session): sizes, the
pane in front of each place, what moved, closed and was put away. Pages with
no screen of their own share one. Which pane at the foot is open and how high
the foot is belong to the window, on every page alike (`Frame::drawer`,
`Widths::drawer`). A window nobody has arranged docks Problems when the first
document opens (`Panes::fresh`), and **Reset layout** makes it so again.
**Lock layout** takes away the gaps' drags and the moves, and refuses
`layout.set`'s. Panes come and go with no motion.

`layout.get` and `layout.set` read and set all of it
([agent-api-workspace.md](agent-api/agent-api-workspace.md#layout)).

### The World's dock

A page with no [screen](screens.md) draws its document as two fixed regions
(`app::dock`, drawn by `ui/frame/docking.rs`), beside the same panes at the
foot.

```text
+-----------------------------+-+--+---------------------+
| main: the page in front     ||| R | the tool's name     |
|                             ||| A +---------------------+
| (library sidebar at left)   ||| I | side: the Inspector |
|                             ||| L | or a World tool     |
+-----------------------------+-+--+---------------------+
```

| Region | Holds | Chosen by |
|---|---|---|
| Library | the tag library sidebar | `frame.library`; folded it is a 40 pt rail ([The tag library sidebar](#the-tag-library-sidebar)) |
| Main | World | the page strip ([Pages and focus](#pages-and-focus)); it never hides |
| Side | the Inspector (the Bench), or one of the World's tools: Outliner, Geometry, Encounters, Firefight, Siege, Playtest, Scripts, Cinematics | the rail; the Inspector shows when no tool is in front (`front_of`) |

A region with nothing to show now (no level open, the Inspector while the
tools are in front) takes no room.

The World's tools sit on the side panel's **rail** (`rail_tools`,
`rail_rect` in `ui/frame/docking.rs`):

| Rail | Rule |
|---|---|
| Look | A strip of icon buttons, one a tool, along the side panel's outer edge; the front tool's icon is lit and a tooltip names the tool. The tool's name heads its body (`##side-head`) |
| Click | Picks the tool for the map (`choose_level_tab`, so the shortcuts and `chain.layout {level_tab}` agree) |
| Edge | The side panel's edge nearer the window's edge, so the rail follows the panel to the left or the right |
| Short | A rail too short for its icons (a tall pane at the foot) scrolls with the wheel and brings the front tool into view when it or the rail's height changes (`rail_reveal`). Under the list, **+N** counts the tools out of view (`rail_hidden`); its tooltip names them and a click lists them to pick from (`rail_more`) |

| Part | Rule |
|---|---|
| Side panel | At the right by default; **View → Layout → Side panel on the other edge** moves it (`layout.set {side}`). **View → Layout → Side panel** hides it (`layout.set {side_open}`) and shows it again; a hidden side panel gives the main region its width. Choosing a World tool (the rail, a menu, `chain.layout {level_tab}`, Level → Lightmaps) shows it again |
| Width | The tool column takes its width from the window. The Bench share divides the space left beside the library. A drag pins the width (the backtick key and `chain.layout {here}` let go of a pinned width); a double-click lets go too (`Dock::side_width`) |
| Menus | View → Panels lists the side panel's, checked while open: a row shows the side panel (a tool's row also picks the tool) or hides it when it already shows (`App::toggle_panel`). **View → Layout → Reset layout** puts it back with the panes |
| Kept | One layout across pages (the side's edge, whether it shows, its pinned width) in the session (`Frame::dock`, `app/restore.rs`). A session kept before the regions were fixed (a tree of places and floating panels) loads with the default layout and the rest of the session (`Dock::restore`) |
| Lock | **Lock layout** stops the divider drags, the side panel's rows and `layout.set`'s side and size keys |

While a tag of an open level is on the Bench, the World stays beside it at the
class's share (`ui/frame.rs` `parks_home`), so an edit to the tag shows in the
paired game as it is made. The tag head's **World beside** switch turned off
parks the World. The editor keeps the width beside the tag library sidebar. The game, the camera and the selection are untouched either way,
so going back to the level finds them as they were, and a parked World
releases captured input. A share set for the class in front (below) turns the
switch back to unset, which shows the World.

A tag's page edits it with the World beside it
([editor-tags.md](editor-tags.md#beside-the-world)): no edit there moves the
level's selection.

The viewport's share follows what is in front of the Bench
(`app::bench_share`); a share the user sets beats it, per class.

| Class | In front | Here | Bench |
|---|---|---|---|
| World | Here, a placement, the level's scenario or structure, a brush, a cinematic | 75 % | 25 %, at least 360 pt |
| Form | a tag with no editor of its own, a string table, the Tag data, Bytes and Live lens of any tag | 50 % | 50 % |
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
stack use the full work area. A pane docked at the foot takes its height from them.

| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`), except when the bench in front opened it: a HUD link's HUD tool, a screen link's UI Screens (`sync::brought_by`) |
| the Scenario home's tools, each a panel of the side panel beside the viewport (Outliner, Geometry, Playtest, Scripts, Cinematics) | at Here, the scenario, or a placement in a level |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| Start in place of the Bench | nothing open |

The sidebar's level scope, named after the level, shows the tags of the current map
([Scenario tags](#map-tags), `ui::frame::show_map_tags`). **Tag > Tag library**
and Cmd+L show the sidebar (folded or docked) while the page in front stays;
with no level open it lists everything.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?, library?, level_tab?, drawer?, tags?}` sets the divider,
[sidebar](#the-tag-library-sidebar), World tool, pane at the foot (`drawer`) and [Scenario tags](#map-tags) filters. `chain.get`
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
| Ordinary start | The session is read and held, not applied: the Start Page shows over the default layout and no game starts. **Carry on** names what it reopens and checks it first (`App::continue_check`, `App::continue_session`); see [The Start Page](home.md#home). With the page turned off (`Frame::start_hidden`) a session that checks out opens at once (`App::open_last_session`) |
| Safe start | After a run that did not end, the Start Page also warns that the run did not end and offers **Start safe** (keep the defaults, drop the held session). The dropped session is kept as `session.before-safe-start.json`: while no session is held, the page offers **The session before Start safe** with **Reopen** (hold it again for Continue; its file goes, `App::reopen_before_safe_start`) and **Forget**. **Continue** is the restore: it shows what it brings back and is checked like any Continue (`App::restore_after_crash`). An agent reads the offer in `session.status` and answers it with `session.safe_start` ([agent API](agent-api/agent-api.md#sessionsafe_start)) |
| While held | The session on disk is not rewritten while it is held and the user has opened nothing else, so quitting from the page keeps it. Saving is never off otherwise: once the user opens a level, a package, the repository or a document, that is the session saved, and a safe start with nothing held or one the user moved on from is withdrawn (`App::settle_continue`) |

A start that names a document (`--map`, `--tool`, ...) opens in front of Start and
does not read the session; a `--restore` file (a restart) applies at once.

## Controls

The rows over the page, the foot and every [screen](screens.md) are drawn from
the [component kit](component-kit.md). The old pages' bars use one helper per kind. The standard specifies their colours, states and dimensions. [Studio design standards](design-standards.md)

| Kind | Meaning | Helper in `ui/controls.rs` |
|---|---|---|
| Breadcrumb, tab, segmented control | Follow a path or choose a view | `breadcrumb`, `crumb_separator`, `tab`, `segmented` |
| Action | Perform the named verb immediately | `ghost` on bars, `primary_action_off` for the scenario run command, `action` in forms |
| Menu | Open a list | `menu`, `field_menu` for inspector values |
| Rich menu | A menu of commands, settings and options, each row with its icon, title, explainer and shortcut ([Menus](design-standards.md#menus)) | `rich_menu`, `rich_rows`, `rich_row`, `rich_tiles` |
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
| Actions | keep commands out of navigation groups. The list of open documents follows the tabs; the level picker is the toolbar's **Open** |
| Bench header | view tabs, with a picker at narrow widths. A tag's title band groups name and actions, path and edit destination above its lenses ([tag-editing.md](tag-editing.md#the-tag-sheet)) |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip. The library with a class chosen and command-bar results of one kind leave it out; the Outliner's rows carry their tag as faint meta instead |
| Folded rows | unnamed placements of one tag are one row, `cooke_cutter_1x1 ×11` (`outliner::folds`); its chevron opens it to the numbered placements, and a click on it selects them all ([The Level pane](#the-level-pane)) |

The UI gate and frame shots run `controls::check`.
They check that labelled chrome uses a control kind, follows that kind's
marks, and has a distinct name.

The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its source and name (`here-h1-beavercreek`, `here-ce-3fa2-mymap`), as two games share names.

**Open** on the toolbar and **Level > Scenarios** open the level picker
(`chain_row::maps_popup`, under the button) (`ui/chain_row.rs`), built from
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
| Source card | a source detected in the disc folder that is **not imported** (or out of date) is one card, **Import** (**Update**), whose click starts the install job (`Action::InstallContent`, as the Games page's). A source Studio opens (a Halo 2 disc, a Halo 1 Xbox disc, a Custom Edition folder, the Map Pack, DLC maps) lists its levels as well. A source Studio cannot read lists its levels dimmed once installed (the card's tooltip says why), and one nothing imports (Halo 2 PC maps) is one dimmed card saying so. A **Halo 3** level opens from the imported store (`app::store_levels`: the Halo 2 map the game builds for it, read-only in the sense that Save writes a new package); one the store lacks reads `import to open` and its click imports the disc, then opens it; while that runs it is dimmed and reads `importing` ([Halo 3 in Studio](../../games/h3/import.md#in-studio)) |
| Close level | closes the level and stands in Content |

The sources are the disc folder's (`app::content_sources`, the Start Page's folder),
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

The upright strip at the picture's left has the tools, one in hand at a time.
The bar over the picture starts with that tool's options and ends the same
with every tool (`ui/screens/world/`, [the design](design/world.md)):

| At the right | Holds |
|---|---|
| **View** (reads **Perspective**) | Top, North, South, East and West; Show the whole level (Home), Go to what is selected (F); the flying speed; the field of view |
| **Show** | What the picture marks: names, player starts, flags and goals, volumes, lights, sounds, collision, walkable ground; **Show for** (the presets); every layer by group; **Drawing** (through walls, glass, areas as in the game, the building grid, block-out edges, a plan, size guides) |
| The lamp (Z) | The game's light, or plain colours |
| **Retail**, **Evolve** | The game's lighting as it shipped, or with Evolve. Off while the lamp is out |

Work on a level that is no tool's has a pane at the right while it is in
front, beside the tool in hand's (`ui/screens/world/aside.rs`):

| Pane | Comes with | Goes with |
|---|---|---|
| **Block-out** ([blockout.md](blockout.md#the-block-out-tools)) | **Level > Block-out**, ⇧B, or a pick of a brush | **Leave block-out** |
| **Firefight**, **Siege** ([game-setup.md](game-setup.md#game-types--modes)) | **Game > Firefight** and **Siege**, or a game type's **Show on the map** | **Done** |
| **Playtest** ([playtest.md](playtest.md)) | `chain.layout {level_tab}` and the command pane | **Done** |
| **Physics** ([physics-lab.md](physics-lab.md)) | **Game > Inspect > Physics** | **Done** |

**Walk here** or **Launch** plays the level ([editor-play.md](editor-play.md#walk-here-and-launch)). The game's
menu in the status bar carries pause, resume and stop controls across tabs.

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

Cmd/Ctrl+F is the search of the [Level pane](#the-level-pane). **Areas drawn**
in **Properties**, with nothing selected, lists each BSP as a rich row under **Switch BSP** (its clusters and faces, the open one
current) and **Draw BSP switch volume…**, then the area picker. Double-click
a BSP row or a surface to enter geometry editing.

**New tag…** in the tag library creates a tag source scoped to all maps.
**New scenario tag…** (⇧⌘N) scopes it to the open Halo 2
map. **New screen tag…** in UI Screens offers screen groups for the main menu.
**New HUD tag…** offers HUD groups for the map open in the HUD editor. All four
open one New tag flow, prefilled from the page in front ([new-asset.md](new-asset.md#new-tag)). Studio writes a tag source
with schema defaults into the selected package and opens it through `App::go` (a
camera track starts from the default unit track: [camera-tracks.md](camera-tracks.md)).
Choose a package when no edit target is set. Add any required references and
assets in the package before building it into a map.

The level has its panes beside the picture, as [every screen](screens.md) has.
Studio saves the last tool for each level in the session
(`app::level_tab::LevelTab`).

| Part | Rule |
|---|---|
| Kept | The session keeps the layout (`Frame::widths`, `app/restore.rs`); the layout's file keeps whether the panes beside a tag are put away, the user's for every tag (`Frame::aside_folded`, `Frame::ini`); each tag tab keeps its own pane widths (`app/tag_view.rs`) |

| Pane | Holds |
|---|---|
| Level, left | The tree of what is in the level ([The Level pane](#the-level-pane)) |
| Library, left | The tags, and the pieces to place |
| Properties, right | The fields of what is selected |
| The tool's own, right | Place, Water, Sky and air ([light-lens.md](light-lens.md)), Light: in front when the tool is taken |
| Block-out, Firefight, Siege, Playtest, Physics, right | Each while it is in front |

| Document | Holds |
|---|---|
| Scripts | The map’s scripts in a central document with an outline and source |
| Cinematics | Cutscenes, timelines, camera points and playback. **Drafts** opens shot authoring |

The central document strip keeps the level available beside open tags.
Scripts and Cinematics use the document area, each in a tab from the time you
open it (**Level > Scripts**, **Level > Cinematics**). **World** returns to the level. **Devices** stays available on the Start Page and displays the active
build status while you work.

Pick a tag in the [sidebar](#map-tags) to preview it beside the World.
Selecting a block-out brush or plan mark in the viewport
shows its settings in the **Block-out** pane.

### The Level pane

One tree of what is in the open level, under its search
(`ui/screens/world/level.rs`; `ui/outliner.rs` matches and folds). It is a
pane of the World.

```text
 [ Find in the level                         ]
 > Scenery                                312  o
 v Vehicles                                 4
     warthog                             a_wart
   > ghost                                  3
 > Weapons                                 54
   Creatures                             none
 > Trigger volumes                         11
```

| Part | Rule |
|---|---|
| Search | Every word must match the name, the tag's path, the type or `#index`. The groups that hold a match open and count "3 of 54". With nothing found it says so, with **Clear** |
| Group | Its count and its eye. An empty one is grey, says "none" and has no triangle. Right click places a new one |
| Eye | Hides the kind in the picture (`LayerId::Placement`, the volume layers, the block-out layer). The game still has it. A hidden group is grey and keeps its eye |
| Row | A click selects and leaves the camera; a double click goes to it. Cmd or Ctrl adds or takes away one, Shift takes the run. Right click: go to it, duplicate, place a copy, delete |
| Fold | Placements of one tag with no name of their own are one row with their count (`outliner::folds`). A click selects them all |
| Long group | The first 100, then **Show all 312** |
| Carried | A row carried onto the picture puts a copy where it is let go |
| Selected elsewhere | Its group and fold open and its row comes into view |

A group is `###{kind}` (`###scenery`, `###volumes`, `###blockout`), its eye
`##{kind}-trail`, a placement `{name}###place:{kind}:{index}`, a volume
`###volume-{i}`, a brush `###brush-{id}`, all in the window
`pane-world-level`. The selection is `app.session` (`Action::Select`,
`SelectMany`, `ToggleSelect`).

### The tag library sidebar

The tag library is a fixed region at the window's left edge, from the page
strip down to the panes at the foot, beside the document's pages and the tag tools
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
| Scope | Three tabs: **All tags** lists the library's tree (`ui/library.rs`), the open level's name lists its tags (`map_tags_tool`) and is off with no level open, and **Changed** lists the tags edited here or changed by a package of your own, with their number. A tag a package that ships with the game changes has that package's name on its row and does not count. The level's tab has the gold underline |
| Fold | The pin in the title, or **Hide** in its menu, folds the sidebar to its strip, a rail 40 pt wide like every rail ([Docked columns and stage corners](design-standards.md#docked-columns-and-stage-corners)). Click the Tags icon on the strip to open it |
| Narrow window | under 1200 pt the sidebar starts folded; a click on the strip opens it over the page, with a hairline and a scrim at its right edge. A click on the page, Escape or a tag opened folds it |
| Pages | the sidebar stands beside World, Scripts, Cinematics, a tag's tab, a document's editor and the tag tools (Textures, Strings, Fonts, Make, the Image editor, the Model editor and Clouds; `LinkPage::library_beside`). Every other page (Start, Games, Devices, Imports, the Engine pages, Pose, Extract, VR, the films, the packages, History, Shortcuts, New picture, Lightmaps) takes the whole width. Cmd+L or **Tag > Tag library** there opens the sidebar over the page's left edge, and a click on the page, Escape or a tag opened closes it. Home itself offers **Set up tag library** in a notice above its hero when there is no tag tree |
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
| Click in either scope of the tag library or on a Links row | The **preview** tab: its pin lies on its side; the next preview takes its place (`App::frame.tab_open`, `Tabs::open_tag`) |
| Enter on a tag row, double-click, **Pin** on the tab's menu, a double-click on the tab, an edit of the tag | The tab is kept: the next preview opens a tab of its own (`App::pin_doc`) |
| Cmd/Ctrl-click, middle-click (a list row, a Links row, a reference's **Open**) | A kept tab just after the front one; the front stays (`App::open_tag_beside`, `Action::OpenTagBeside`) |

A document tab's right-click menu opens under the tab
(`ui/shell/tab_menu.rs`), each row with its key:

| Group | Rows |
|---|---|
| Close | **Close** ⌘W, **Close others** ⌥⌘W, **Close to the right**, **Close saved**: a batch close takes only saved documents and never the map's tab (`App::batch_close`), so it asks nothing |
| History | **Reopen closed tab** ⇧⌘T: the tag tab closed last (`App::reopen_closed`) |
| Tag | **Copy path** (`path.group`), **Show in the tag library** |
| Keep | **Pin** keeps a preview tab; **Unpin** lets the next preview replace it (`App::unpin_doc`) |

The Window menu has **Close others** and **Reopen closed tab** with the same
keys.

Several tags open as several tabs. A tag's tab carries its class's icon, and
its tooltip the scope its bench edits with (`App::tab_scope`) ([tag-editing.md](tag-editing.md#the-tag-sheet)). `shell.tabs`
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

### The panes at the foot

In [frame-content.md](frame-content.md#the-panes-at-the-foot).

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

## Command pane

In [frame-content.md](frame-content.md#command-pane).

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
