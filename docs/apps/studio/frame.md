# The frame: Content, Chain, Bench

[Home](home.md#home) stays pinned first in the strip. Studio opens there on
an ordinary launch. From it you can open a level, start a scenario,
continue a session or open Devices, Packages, Game content or Games.

**Games** is its own tab: it shows the disc folder's sources by game, installs them and opens their maps ([home.md](home.md)), or starts a new map from a starter; **File > Games** opens it. **View > Home** (Cmd+1) brings it forward while the map and its edits remain open.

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
 | Level    v | Home | coagulation* | warthog.vehicle x       v | Properties |  documents
 |            +=================================================+            |
 |            |                                                 |            |
 |  a pane    |               the document in front             |  a pane    |
 |            |                                                 |            |
 | Level Lib  +-------------------------------------------------+ Prop. More |  panes' tabs
 +------------+-------------------------------------------------+------------+
 | Problems 3   Output   Changes   Review   Console                          |  put away
 | Ready                       Bake lightmaps 42%  2 errors   No game running|  status
 +---------------------------------------------------------------------------+
```

| Row | Code | Holds |
|---|---|---|
| Title | `ui/shell/chrome.rs` | the product's mark, the name of the tab in front (`*` after it while it has unsaved work) and the find box, which opens the [command pane](#command-pane). On macOS the row is the window's own title bar: the system's lights stand at its left, a drag moves the window and a double press fills the screen |
| Menus | `ui/native_menu.rs` | every command ([Menus](#menus)). macOS shows the same menus in the system's menu bar too |
| Toolbar | `ui/shell/toolbar.rs` | history, files, undo, the game, what waits on you, the package ([The toolbar](#the-toolbar)) |
| Documents | `ui/shell/doc_tabs.rs` | one tab for each open page and document, over the document and no wider ([Documents](#documents)) |
| Panes | `ui/shell/docks.rs` | what stands round the document: a title each, tabs at the foot of a place with more than one, and at the window's edge the words of those put away ([Docking](#docking)) |
| Status | `ui/shell/foot.rs` | what the next press does, then the work running, the newest unseen error, the screen's own cells and the game ([The status bar](#the-status-bar)) |

The **Window** menu ends with the panes of the page in front, ticked while
they show. **View > Layout** has **Fold the panes away**, **Lock layout**, which
keeps every pane where it is and as wide as it is, and **Reset layout**. Its other rows and
**View > Panels** are for the side panel of a page with no screen yet
([The World's dock](#the-worlds-dock)).

### Where each kind of item goes

Each kind of item has one place, and none is listed in two (a test in
`headless.rs`):

| Item | Place |
|---|---|
| Commands | the menus; the ones used all the time are on the toolbar too, as the same command |
| Open maps and documents (a tag, a script, a package), and the link pages (Session, Rendering, Objects, Devices, Games, VR, Captures, Packages, Strings, Fonts) | the document tabs: the link pages first, then the documents, each in open order, until a tab is dragged to another place |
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
| Play | plays the open level, and is lit and says **Playing** while the game has the pointer and keys. Its arrow lists the ways to play, and the box after it what you play as. With a package that changes the level its tooltip says `Play with <package>` and the list has **Without the package** ([With the package](editor-play.md#with-the-package)) |
| Where Play goes | after Play: this computer, or a [device](design/devices.md#from-anywhere). Play then says **Play on Living Room**, and Pause, Resume and Stop are that device's |
| Building, Game audio is off | beside Play: the package on its way in and how long it has taken; and, once a sound was saved from the level, that the game is silent, with **Turn on** |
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
| **All packages...**, **Open Changes** | The [Changes page](design/changes.md) on the working package: every package in the order it loads, what the one shown changes, its history and the levels it reaches |
| **New package...** | Names a package and makes it the working one, or picks one there is (`ui/package_dialogs.rs`) |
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
| File | New ▸ (scenario, scenario from mesh, picture, picture like another, picture or sound from code, material, sound, sound or model from a file, effect, tag, block-out materials, material look: [what each is made with](asset-makers.md#what-each-kind-is-made-with-makekinds)), Open ▸ (disc or map, maps folder, package), Games, Save, Save all, Close scenario, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, Command pane..., the two write rules. Edit follows the panel with the keys |
| View | Back, Forward, Home (Cmd+1), World, Frame scenario, Frame selection, Snapping ▸, Halo 1 overlay, Sky and air, Review, Assistant, Layout ▸ (Fold the panes away (F11), Lock layout, Side panel, Side panel on the other edge, Reset layout), Panels ▸ (the side panel's) |
| Level | Scenarios (⇧⌘O), Scripts (⌥⌘S), Cinematics (⌥⌘C), Lightmaps (⌥⌘L), Forge (⇧F), Block-out (⇧B), then the World's tools as its strip has them: Select (Q), Move (G), Rotate (R), Size (S), Along its own axes (⌥X); Place (A), Path (P), Volume (V); Ground (T), Paint (B), Water (W), Sky and air (K), Skybox (⌥⌘K), Light (L). A tool's row takes it in hand and brings World forward. Then Change colours together (⌥⌘R), Level picture (⌥⌘I), the level's colours and pictures ([colour.md](design/colour.md#change-many)) |
| Tag | Library, Clear tag filters, Extract, Strings, Fonts, UI screens, HUD |
| Game | Play, Stop, Pause, Resume, Step, Edit, Preview in game, Game types ▸ (Game types, Skulls, Campaigns, Firefight, Siege, Rules script, Playlists for a Live admin and their files), the game switches, Start the game ▸, Pending edits, Inspect ▸ (Session, Rendering, Objects, Physics, Profiler, VR) |
| Animate | Pose, New cinematic, Cinematic drafts, Captures (Theater's clips are inside it) |
| Tools | Check, Devices, Live account, History, Git, Bots and training, Settings (⌘,), Component kit |
| Window | Next and Previous tab, Close page, Close others, Reopen closed tab, Minimize, Zoom, Bring All to Front, then the panes of the page in front, each with its key (⌥1 to ⌥4). A row shows its pane and goes to it, or closes one that shows |
| Help | The guide (F1), Keyboard shortcuts |

F10 opens the first menu. With one open, the pointer over another title or
Left and Right move to that one, and a title's underlined letter picks it.

The old ids `game-variants` and `clips` name Game types and Captures
(`catalogue::RENAMED`). Tests in `catalogue.rs` hold that no id
sits in two menus, no key is bound twice, and every id the menus had
before resolves to one place.

### Documents

The tabs over the document (`ui/shell/doc_tabs.rs`) are Home, the open level,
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
| Cross | closes the tab, asking about its edits. Home and the level have none |
| Tooltip | where a tag's edits land (one map, or every map that uses it), and what is unsaved |
| The arrow at the end | every open document, the hidden ones among them |

### Pages and focus

One page is in front at a time, alone or with another at rest beside it
([Two documents at once](#two-documents-at-once)). One description names it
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
| 1 | the chain is on a link page's link | that link page, Home (`home`) among them |
| 2 | a library tag is open with no tab and no level | Tag, a page of its own that shows only while in front |
| 3 | the map's tab is in front, or none with a level open | World, or Scripts, Cinematics or Sky while the level's tools are in front on that tab |
| 4 | another tab is in front | that document |
| 5 | nothing else is open | Home |

Home is a permanent link page (`LinkPage::Home`). **View > Home** (Cmd+1) brings
it forward.
The rows over the page and the foot stay in place. Opening a level, a
package or a file brings it in front of Home.

| Page | Key | Body it draws |
|---|---|---|
| Home | `home` | its own page (`page:home`, `ui::screens::home`): where you were, the ways in, and [what needs an answer](home.md#needs-attention) |
| Guide | `guide` | its own page (`page:guide`, `ui::screens::guide`): [the guide](design/guide.md). `guide:<page>` opens one page of it, and the tab has that page's name |
| World | `world` | the dock. Pinned after Home while a level is open. The map's tab is this page |
| Scripts, Cinematics, Sky | `scripts:<map>`, `cinematics:<map>`, `sky:<map>` (`scripts`, `cinematics`, `sky` for the open level) | their own screens (`ui::screens::script`, `ui::screens::cinematic`, `ui::screens::skybox`). They are the open level's: another level's key is refused. Each has a tab from the first time it is opened until it is closed or its level is (`Tabs::level`, `App::close_level_page`) |
| Session, Rendering, Objects | `session`, `rendering`, `objects` | one screen and one tab, opened at that part: [the running game](design/running-game.md) |
| Devices | `devices` | its own screen (`page:devices`): [Devices](design/devices.md) |
| Games | `games` | its own screen (`page:games`): every disc and folder of maps, what is converted, and what failed ([Games](design/games.md)). `imports` names it too |
| Bots and training | `training` | its own page (`page:training`): [a clanker's training](design/training.md), and the open level's matches and superbounces |
| Pose | `pose` | its own page (`page:pose`): the [Rig](design/rig.md) screen |
| History | `history` | its own page (`page:history`): [everything that was done](design/history.md), and the way back to it |
| Git | `git` | its own page (`page:git`): a [project's folder in Git](project-history.md#the-git-page) |
| Make | `make` | its own page (`page:make`): [pictures like another, and pictures and sounds from code](asset-makers.md#the-make-page) |
| Clouds, Keyboard shortcuts, New picture, Generate lightmaps, Settings, Component kit | `clouds`, `shortcuts`, `new-asset`, `generate-lightmaps`, `settings`, `kit` | its own page (`page:<key>`): the tool, under its page header ([Tool pages](#tool-pages)) |
| VR | `vr` | its own page (`page:vr`): the [VR](design/vr.md) screen |
| Captures, Packages, Strings, Fonts | `films`, `packages`, `strings`, `fonts` | `bench` (full width), the link with its head |
| UI, HUD | `ui`, `hud` | `bench`: their tool's document tab, open with no screen or HUD in it |
| Playlists, Skulls, Campaigns, Game content | `playlists`, `skulls`, `campaigns`, `game-content` | `bench`: a tab of its own, open with nothing in it until it is closed |
| Game content | `game-content`, or `game-content:<origin>` for the game types from one place (`built-in`, `example`, `package`) | `bench`: the Game setup document's list (`game_setup.hub`). Closing it hides it, with no prompt |
| The game type page | `rules`, or `game-type:<game type>` (`game-type:Slayer (built in)`) | `bench`: the script editor and its Script, Variants and Map setup lenses. One tab; another game type replaces the script through Save, Discard or Cancel (`App::rules_replace`) |
| An item | `tag:<group>:<path>`, `package:`, `item:`, `voice:`, `forge:`, `film:<path>`, `shot:<path>`, `clip:<in>-<out>:<film>` | the tab or page the item opens in: a tag's tab, a Forge variant's, Captures for a film, a shot or a clip |
| A document | its tab's key | `bench` for playlists, a script, the setup pages, a screen, a HUD or a package, and for a voice, a Forge variant or a package item with no level open; the dock for the map, a tag, and a tool's document its tag's link brought |

**Link pages.** A link page is a page a chain link opens with no document
tab of its own (`LinkPage`): `game:vr`, `game:session`, `game:rendering`,
`game:objects`, `devices:builds`, `films:`/`film:`/`shot:`,
`pkg:`, `text:`, `font:`, `pose:`, which the menus, `pose.open` and
`shell.open` open, and the tools' `tool:<key>`. The inspector shows a game face
(`game:face/...`) on the Bench of the page in front.

Home is always in the strip. Each other link page joins the strip the
first time its link comes to the front (`App::sync_pages`). Selecting
its tab returns to the link it was left on.

Middle-click or **Close page** removes an unpinned link page. When it
was in front, Studio shows the front document, then the newest remaining
link page, then Home (`App::close_link_page`). Closing the last tag or
tool tab with no level open also returns to Home.

Link pages draw outside the dock. The Inspect pages, Devices, Games,
Pose, Extract and the tool pages draw their own page. The others use
the full-width Bench.

**Opening a page.** Every page opens one way, by its key
(`App::open_page`, run as `Action::OpenPage`): the menus'
rows, the tabs and `shell.open {page}`. There is one
of each page; opening one that is open brings it forward.

| Menu row | Key | With nothing to show |
|---|---|---|
| Game > Session, Rendering, Objects | `session`, `rendering`, `objects` | no game: the page says so and has the button that starts or chooses one ([Running game](design/running-game.md#with-no-game)) |
| Game > VR | `vr` | no headset: the VR page's own state |
| Tag > Menus and HUD | `ui` | the page in the view it was in ([design/hud-ui.md](design/hud-ui.md)) |
| Tag > HUD | `hud` | the same page on the level's HUD, or with the pictures of every HUD when there is none |
| Tag > Strings | `strings` | the same page with **Every string** at the foot |
| Tools > Devices | `devices` | no device: the page says what is missing |
| File > Sources > Games | `games` | no disc folder or store: it asks for the Halo 2 disc |
| Animate > Pose | `pose` | with no map the page offers **Open Home**, with no character the list of them (`ui::screens::rig`) |
| Tag > Extract | `extract` | no map in front: the page says so and has the button that goes to Home |
| Tag > Library | `tags` | shows the [Library](#the-library) beside the page in front and focuses its search. Indexing or empty, the Library says so |
| Tag > Strings, Fonts; Animate > Captures | `strings`, `fonts`, `films` | their own empty states |
| Game > Game types > Skulls, Campaigns, Rules script, Playlists (a Live admin's; also under Tools > Live account) | `skulls`, `campaigns`, `playlists`, `rules` | the tab opens empty and stays until it is closed |
| Game > Game types > Game types | `game-content` | Game content, every row |
| Help > Keyboard shortcuts (Cmd+/) | `shortcuts` | every key, found by command, keys or place, with the places in a pane at the left; Cmd+/ again, Escape or Close closes it |

`world`, `scripts`, `cinematics` and `sky` open the same way, as `home` does as a link page; World,
Scripts, Cinematics and Sky need a level (refused without one). The old open
actions are the same opens: `OpenEngineVr` is `vr`, `OpenText` `strings`,
`OpenFonts` `fonts`.

The strip, in order: World (while a level is open), its Scripts,
Cinematics and Sky if they are open, Tags, the link pages in the order they opened,
then the other tabs (`App::strip_pages`). The switch draws the same order. Tabs of
one name are told apart by the nearest part of their key that differs
(`kit · test` beside `kit · other`, `told_apart` in
`app/shell.rs`). A level dragged from Games opens when it is let go on the strip
(`ui::shell::level_drag`).

**Deep links.** Every link to a page or an item resolves in one place,
`App::go` (`Dest` in `app/shell/view.rs`; `Action::Go` queues one), so the
same asset opens the same tab from any of them:

| Route | `Dest` |
|---|---|
| A Problems row (`App::open_problem`) | the script (`Key("rules")`), a tag's field (`Field`), a package (`Key`), the browser's reveal (`Level`), a tool (`Tool`) |
| A review (`App::review_open`) | a bitmap's tag (`Doc`), a screen (`Key("ui")`), a tag (`Key`), a plan's read (`Level`) |
| A pick in the viewport over Tags (`ui::dispatch_actions`), a field's placement reference | `Tool(Scenario)` |
| A reference followed in a tag, a row of a tag list (`ui::frame::hop`) | `Hop` (`App::hop_to`) |
| A row of Game content | `Key(row id)`: the game type page |

A route that edits the level brings World forward (`App::open_world`): a
level tool, a placement revealed, a plan's read, block-out turned on, a
viewport pick. World keeps the level tool it was left on; Scripts,
Cinematics and Sky give way to it. With no level open the Library shows every level's tags and the front page stays. No
other code writes the focus: `deep_links_write_no_focus_of_their_own`
(`app/shell_tests.rs`) holds the old writers (a tool switch, a direct tool
write) at zero in the deep-link files.

**Keys.** Shift+Cmd+] and Shift+Cmd+[ step to the next and the previous
page of the strip, wrapping, those its width hides included; Cmd+W closes
the unpinned page in front, Scripts, Cinematics and Sky among them, as **Close
page** does (`App::close_front_page`),
Alt+Cmd+W closes the other saved documents and Shift+Cmd+T reopens the
tag tab closed last. They are the catalogue's **Window** commands (Next
tab, Previous tab, Close page, Close others, Reopen closed tab;
`catalogue::keyed`), so the key and the menu row are one command.

**Save and Undo follow the page in front.** File > Save and Cmd+S save
the visible page's document (`App::visible_doc`, `App::save_action`):
the tab in front, the map for World, Scripts, Cinematics and Sky. Strings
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
| A material of our own | `material:<number>`, its number in `shader.graph.list` |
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

**Closing.** Home and World have no close button. Middle-click, the cross
and **Close page** close the others (`ui/shell/doc_tabs.rs`).
**File > Close scenario** closes the level after checking for unsaved
edits. Agents close the scenario with `shell.close {doc: "map"}`.

`shell.close {doc: "scripts"}`, `"cinematics"` and `"sky"` close those tabs of the open
level. Closing `home` or `world` through `shell.close` is refused. A chain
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
`can_undo` and `can_redo`), `split` (the page that rests, or null), `history` (tab keys, least recent
first) and `mismatches` (`count` since the start, `kept`). Each tab also
answers its `key`.

### Two documents at once

A tab dropped at a side of the document splits it (`app/split.rs`,
`ui/shell/halves.rs`). One half has the page in front, as it is alone. The
page in the other *rests*: it is drawn, and nothing else.

```
+-- kit.itmc --------------- x +-+-- battle_rifle.weap ------ x +
| its bar                      | | Press here to work in it     |
| its form, with the keyboard  | | its form, only seen          |
+------------------------------+-+------------------------------+
  front: panes, tools, status     rests: scrolls, shows its tips
```

| Gesture | Does |
|---|---|
| Drag a tab to a side, or its menu's **Show at the left**, **right**, **top**, **bottom** | stands it there. The page in front keeps the front: moved itself, the document used last rests at the other side |
| Press in the half that rests, or its title | its page comes to the front and the other rests where it stood. The press is the page's own: a field pressed is picked |
| Hold a thing over it for 600 ms | the same, so the drop can go inside |
| Drag the gap, or the arrows on it | sizes the two; a double click makes them even |
| The cross over a half | the other page alone. Both tabs stay |
| **Show alone** on a tab's menu | that page alone |

| Page | In front | At rest |
|---|---|---|
| A tag shown as its fields | yes | its form, with its own search, open lists and scroll |
| A Halo 2 level | yes | the picture as it was last drawn: its camera, keys and tool are one for the window |
| A level in the browser, a tag's bytes or its kind's page, every other page | has all the room, and the split waits behind it | no; the drop and the menu say why |

The front is the front. `App::front_page`, the chain, the tabs, their history
and the documents visited are never those of the page that rests. While its
half draws, `App::drawing` holds its link, and a screen that can rest asks
`App::drawn_link` for what it draws
(`Screen::beside`, `Screen::rest`, [screens.md](screens.md#the-trait)). Keys
and buttons do not reach it (`kit::keys::seen`), the commands it asks for are
dropped, and its form is a second one that trades places with the window's
while it draws (`ui::tags::Resting`).

A split ends when a page of it closes. Its pages are kept tabs, so a preview
does not take one. It is not kept over a restart. `shell.split` is the same
from the API.

### Tool pages

A tool is a tab; a modal only asks. Every tool or editor Studio has opens
as one page of the strip, never as a window over the frame
(`app/shell/tool_pages.rs`, `ui/tool_pages.rs`):

| Tool | Key | Opened by | Its switch |
|---|---|---|---|
| Make | `make` | File > New > New picture like another... and New picture or sound from code..., `shell.dialog {id: "make"}` | `maker.ui.open` |
| Git | `git` | Tools > Git | `history.shown` |
| Keyboard shortcuts | `shortcuts` | Help > Keyboard shortcuts, Cmd+/ | none |
| New picture | `new-asset` | File > New > New picture..., File > New, the command pane, `asset.new.open` | `new_asset.form.open` |
| Generate lightmaps | `generate-lightmaps` | the Light tool's **Bake several levels** | `light_bake.dialog.open` |
| Settings | `settings` | Tools > Settings, Cmd+, ([notices.md](notices.md#settings)) | none |
| Component kit | `kit` | Tools > Component kit | none |
| Bots and training | `training` | Tools > Bots and training, `train.*`; Engine simulations opens its Superbounce view | none |

- **One tab each.** Opening a tool that is open brings its tab forward.
  `shell.open {page: "<key>"}` and `shell.dialog {id: "<key>"}` open the
  same tab; `shell.dialog {id, open: false}` closes it.
- **In step.** `App::sync_tool_pages` keeps each switch and its tab
  together from what changed since the last frame: the switch on opens the
  tab, the tab opened turns the switch on, closing either closes the other.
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
| The window's own | Problems, Output, Changes, Review, Console ([The panes at the foot](frame-content.md#the-panes-at-the-foot)) | they stay at the foot of every page, and one closed is closed on all |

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
| Fold every pane away | F11, or a double click on the document's tab: all of them go to the window's edge, on every page, and the arrangement is kept. The same again brings them back, and so does asking for any one of them |

One part of the page has the keyboard (`ui/shell/focus.rs`). A pane that has
it has a title of the accent, and every other title is grey; the front
document's tab is grey while a pane has it. A menu open over a part leaves
that part as it was.

| Key | Goes to |
|---|---|
| ⌥1 to ⌥4 | the first to the fourth place with a pane docked: left, right, below, foot |
| ⌥0, Escape | the document |
| ⌥F6, ⇧⌥F6 | the next part, or the one before |
| ⌘; | the search of the pane at the left, or its rows when it has none (`field::seeking`) |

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
(`app::dock`, drawn by `ui/frame/docking.rs`), among the same panes as any
page.

```text
+-----------------------------+-+--+---------------------+
| main: the page in front     ||| R | the tool's name     |
|                             ||| A +---------------------+
|                             ||| I | side: the Inspector |
|                             ||| L | or a World tool     |
+-----------------------------+-+--+---------------------+
```

| Region | Holds | Chosen by |
|---|---|---|
| Main | World | the page strip ([Pages and focus](#pages-and-focus)); it never hides |
| Side | the Inspector (the Bench), or one of the World's tools: Outliner, Geometry, Encounters, Firefight, Siege, Playtest | the rail; the Inspector shows when no tool is in front (`front_of`) |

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
parks the World. The editor keeps the width between the panes. The game, the camera and the selection are untouched either way,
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

The standalone Textures, HUD and variant editors and the package
stack use the full work area. A pane docked at the foot takes its height from them.

| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`), except when the bench in front opened it: a package HUD link's HUD page, a screen link's UI screens (`frame::brought_by`). Picking another screen gives the tab back to all of them (`App::leave_screen`) |
| the Scenario home's tools, each a panel of the side panel beside the viewport (Outliner, Geometry, Playtest) | at Here, the scenario, or a placement in a level |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| Home in place of the Bench | nothing open |

The [Library](#the-library) on **This level** lists the tags of the current map
(`ui::frame::show_map_tags`). **Tag > Library** and Cmd+L show it while the page
in front stays; with no level open it lists every level's.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?, library?, level_tab?, drawer?, tags?}` sets the divider,
[Library](#the-library), World tool, pane at the foot (`drawer`) and [tag](#map-tags) filters. `chain.get`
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
| Ordinary start | The session is read and held, not applied: Home shows over the default layout and no game starts. **Carry on** names what it reopens and checks it first (`App::continue_check`, `App::continue_session`); see [Home](home.md#home). With the page turned off (`Frame::start_hidden`) a session that checks out opens at once (`App::open_last_session`) |
| Safe start | After a run that did not end, Home also warns that the run did not end and offers **Start safe** (keep the defaults, drop the held session). The dropped session is kept as `session.before-safe-start.json`: while no session is held, the page offers **The session before Start safe** with **Reopen** (hold it again for Continue; its file goes, `App::reopen_before_safe_start`) and **Forget**. **Continue** is the restore: it shows what it brings back and is checked like any Continue (`App::restore_after_crash`). An agent reads the offer in `session.status` and answers it with `session.safe_start` ([agent API](agent-api/agent-api.md#sessionsafe_start)) |
| While held | The session on disk is not rewritten while it is held and the user has opened nothing else, so quitting from the page keeps it. Saving is never off otherwise: once the user opens a level, a package, the repository or a document, that is the session saved, and a safe start with nothing held or one the user moved on from is withdrawn (`App::settle_continue`) |

A start that names a document (`--map`, `--tool`, ...) opens in front of Home and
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
`App::level_catalog` (`app/level_catalog.rs`). The VR page's scene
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

The sources are the disc folder's (`app::content_sources`, Home's folder),
named by each game's finder through the registry
([Level sources](../../dev/multi-game.md#level-sources)); a level has the
name it has everywhere
([A level's name](design/games.md#a-levels-name-and-picture)) and its
tooltip says its map file; its picture is from its game's finder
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
opens on the first point's pose, as the level has it
(`cinematics::opening_camera`, `App::see_moved_opening`). The viewport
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

**New tag** in the Library creates a tag source scoped to all maps.
**New scenario tag…** (⇧⌘N) scopes it to the open Halo 2
map. **New screen tag…** in UI screens offers screen groups for the main menu.
**New HUD tag…** offers HUD groups for the map shown on the HUD page. All four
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
| Sky | The [Skybox](design/skybox.md): what is in the sky, from the level and from outside, over the day |

The central document strip keeps the level available beside open tags.
Scripts, Cinematics and Sky use the document area, each in a tab from the time you
open it (**Level > Scripts**, **Level > Cinematics**, **Level > Skybox**). **World** returns to the level. **Devices** stays available on Home and displays the active
build status while you work.

Pick a tag in the [Library](#the-library) to preview it.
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

### The Library

The Library is one pane, the same on every page (`ui/screens/library.rs`,
the tags' list `ui/library.rs`, state `frame.library` in `app/frame.rs`).
It starts at the left and docks, moves, sizes, closes and is put away as any
pane ([Docking](#docking)): each page keeps its own. It is no tab and no
page: showing it never changes the page in front.

```text
+----------------------+---------------------------+
| Library          v p |  the page in front        |
| Pieces|Tags|Art  [This level v]                  |
| [ search ]    [filter][new]                      |
| 3 of 4  in ...  Show all                         |
| > objects        214 |                           |
|   warthog.vehicle vehi                           |
+----------------------+---------------------------+
```

| Rule | Behaviour |
|---|---|
| Pages | It stands beside World, Scripts, Cinematics, Sky, a tag's tab, a document's editor and the tag tools (Strings, Fonts and Make; `LinkPage::library_beside`). Every other page has the whole width, and has the Library while it is asked for there (`frame.library.asked`): Cmd+L or **Tag > Library** brings it, and closing it or going to a page that starts with it ends that |
| Width | 240 pt; a drag on the gap beside it sets it, a double-click gives the usual one back. The session keeps it with the page's layout (`app/panes.rs`) |
| Sides | **Pieces** lists what the World places, **Tags** the tags, and **Art** the [art bible's](visual-bible.md) cards and articles where there are some |
| Tags of | The menu beside the sides: **All levels**, **Changed** (the tags edited here or changed by a package of your own), **Favourites** and, with a level open, **This level**. A tag a package that ships with the game changes has that package's name on its row and does not count as changed |
| Filter | The menu beside the search: how the tags are arranged (**By folder** or **By class**; matches **As a list** or **In folders**), the classes, the origins, the levels, **Go to the open tag** (opens its folders and scrolls to it) and **Read the tags again**. The tool is lit while a class, an origin or a level narrows the list |
| New tag | Makes one beside the tag picked. Held, right-clicked, or Down on it, it lists every row of **File > New** |
| Narrowed | A line over the list says how many tags match, with **Show all**. Nothing narrowing it, there is no line |
| Drag | A tag's row goes onto a reference field, a list's header, the World, a Cinematic or a package |
| Right-click | The [row's menu](design/tags.md#library): open, uses, copy, take out, favourite. **What uses it** opens the tag with its **Used by** pane in front |
| No tag tree | The list says so, with **Set up tag library** |
| Tag with no tab | A tag opened from the Library with no level and no tab shows as the `tag` page, in the strip only while in front |

Every row is one line (`kit::row::Row`, 18 points): its class's icon
(`ui/tags/class.rs`), the tag's file name with its class as the extension
(`warthog.vehicle`), and its class code faint at the right. A folder has the
number of tags under it there. A changed tag has a `*` after its name, and a
tag that cannot be written is dim.

A class is named from one table (`app/kinds.rs` `GROUP_WORDS`, through
`kinds::group_label`). A group code is normalised to lower case, so `bipd`,
`BIPD` and `bipd ` are one class: **Biped**, the code in the tooltip. A class
with no word shows its lower-case code. Search takes the code in any case, the
word or Guerilla's extension ([Tag browser](frame-content.md#tag-browser)).

Keys in the Library (`App::library_key`, `ui/library.rs`):

| Key | Does |
|---|---|
| Cmd+L | Shows the Library's tags and focuses their search, on any page. With the keyboard in the pane it gives it back to the page and leaves the pane open |
| Cmd+F | in the pane, takes the search of the side in front |
| Tab | moves the keyboard's ring through the pane's parts; Left and Right fold and open a row |
| Up, Down | move the cursor through the rows |
| Enter | opens the row's tag in a kept tab; Alt+Enter opens its fields |
| Click, Down/Up to a row | opens the tag in the **preview** tab; the next click replaces it |
| Double-click | keeps the tab |
| Escape | gives the keyboard back to the page |
| Cmd+W | closes an unpinned page in front and leaves the pane alone |

`shell.open {page: "tags"}` focuses the current scope. `shell.panel {panel: "library" | "tags-home" | "repository"}` shows the Library on every level's tags, `scenario-tags` and `map-tags` on the open level's (`REFUSED` with no level open); the page in front stays and the answer carries `library: {open, width, scope}`. `chain.layout {library}` and `layout.set {library_open, library_width}` set the pane of the page in front, as `layout.set {panes, pane_sizes}` does ([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

### Map tags

`chain.layout {tags}` answers the open map's tags, the scenario's among them,
in one group a class (`app/map_tags.rs`), narrowed for the agent that asks.

| Key | Narrows to |
|---|---|
| `types` | the classes named (`map_tags::CLASSES`); none is every class |
| `text` | the tags with every word in their path (either slash) or naming their type. Exact names lead each group, then name prefixes, name parts and folders |
| `uses` | the tags that reach one tag (`tag_api::uses`). The placements that use it are outlined in the viewport until it is null |

`maps`, `mode`, `group_by` and `results` are the Library's own filter and
arrangement ([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

### Tag hover card

Use `h1` or `h3` at the start of a search in the Library
to inspect a converted store. Pick a donor level and check the dependency
list against the open map before writing a take. A blocker prevents the
write. The picker for an existing reference lists tags available in the
current map.

The Library's tree and its search results, and
reference fields share one card (`ui/tag_preview.rs` `Card`). A row calls
`preview::offer` (or `offer_keyboard` for a list's own cursor) and the command
bar's draw, which runs after the windows each frame, shows it beside the row. It
takes no focus or clicks.

| When | The card shows |
|---|---|
| At once | Name, type, game, literal path, then where it is in one line (`tag_preview::place_line`): how many maps hold it and whether the shown map, the one the scope chip names, is one (`In 32 maps, not 00a_introduction`); for a picture or a sound, its slot at its final size with a skeleton in it ([Preview slots](design-standards.md#preview-slots)) |
| After 0.27 s (`PEEK_DELAY`) | The draft bitmap or a framed model ([in the light picked](level-lights.md#the-light-of-an-objects-picture)), fitted in a 320 by 240 slot, or the waveform in a 56 pt band (its length and `Space plays`), fading in over the skeleton a frame after the delay; a tinted decal or a particle render for `effe` and `prt3`. A shader or legacy particle can show a labelled source bitmap |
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
| Click in the Library or on a Links row | The **preview** tab: its pin lies on its side; the next preview takes its place (`App::frame.tab_open`, `Tabs::open_tag`) |
| Enter on a tag row, double-click, **Pin** on the tab's menu, a double-click on the tab, an edit of the tag | The tab is kept: the next preview opens a tab of its own (`App::pin_doc`) |
| Cmd/Ctrl-click, middle-click (a list row, a Links row, a reference's **Open**) | A kept tab just after the front one; the front stays (`App::open_tag_beside`, `Action::OpenTagBeside`) |

A document tab's right-click menu opens under the tab
(`ui/shell/tab_menu.rs`), each row with its key:

| Group | Rows |
|---|---|
| Close | **Close** ⌘W, **Close others** ⌥⌘W, **Close to the right**, **Close saved**: a batch close takes only saved documents and never the map's tab (`App::batch_close`), so it asks nothing |
| History | **Reopen closed tab** ⇧⌘T: the tag tab closed last (`App::reopen_closed`) |
| Tag | **Copy path** (`path.group`), **Show in the Library** |
| Keep | **Pin** keeps a preview tab; **Unpin** lets the next preview replace it (`App::unpin_doc`) |
| Place | **Move left**, **Move right**: as a drag along the strip does (`App::move_tab`). Start and the level stay first. A tab opened later goes last |
| Beside | **Show at the left**, **right**, **top**, **bottom**, **Show alone**: [Two documents at once](#two-documents-at-once). A row that cannot run says why |

The Window menu has **Close others** and **Reopen closed tab** with the same
keys.

A level's tab has the level's name, and its tooltip says its map file.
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
