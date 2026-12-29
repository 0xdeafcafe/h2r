# The frame: Content, Chain, Bench

[Home](home.md#home) is first in the document list until it is closed. It opens or creates a
level, continues a session and opens Devices, Packages, Game content or
Games. A start with nothing to reopen shows it. With content ready and the
last document or page closed, the desktop shows the empty document with the
Library, Properties and the shortcuts for finding, opening, creating and
opening the Start page.

**Games** is its own tab: it shows the disc folder's sources by game, installs them and opens their maps ([home.md](home.md)), or starts a new map from a starter; **File > Games** opens it. **View > Home** (Cmd+1) brings it forward while the map and its edits remain open.

Four rows stand over every page and one under it (`ui/shell/`). Between them
is the document in front. Every route uses a [screen](screens.md)
with [panes](#docking) round the document.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the tag library holds: the tags of every map |
| Package | a group of changes you want to release; saves go to the working package ([Saves to](#saves-to)) |
| Tag | one file of the tree, by path and type |
| Level tag | the `scnr` tag at the root of the level |
| Resources | cache data that no tag owns |

## The window

```text
 +---------------------------------------------------------------------------+
 | (i) coagulation* - ick                         [ Search or run anything ] |  title
 | FILE EDIT VIEW LEVEL TAG GAME ANIMATE TOOLS WINDOW HELP                   |  menus
 | <- v ->  New v Open Save Save all | Undo Redo | > v || [] () # [Unsorted v] |  toolbar
 +------------+-------------------------------------------------+------------+
 | Level    v | coagulation* | warthog.vehicle x              v | Properties |  documents
 |            +=================================================+            |
 |            |                                                 |            |
 |  a pane    |               the document in front             |  a pane    |
 |            |                                                 |            |
 | Level Lib  +-------------------------------------------------+ Prop. More |  panes' tabs
 +------------+-------------------------------------------------+------------+
 | Problems 3   Output   Changes   Review   Console   Chat                    |  put away
 | Ready                       Bake lightmaps 42%  2 errors  Game not running |  status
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
keeps every pane where it is and as wide as it is, and **Reset layout**.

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
| The running game | the status bar's last cell but one: a press opens its session menu |
| Guilty Spark | the status bar's last cell: a press puts him away or brings him back ([spark.md](spark.md#his-place-in-the-corner)) |
| The Live account | **Tools > Live account** |
| World tools | the tool strip and the [World's dock](#the-worlds-dock) |
| The face or pixel picked in the picture | the Inspect pane beside the World |
| The viewport's own controls | the bar and the strip of the World's screen |

### The toolbar

| Tool | Does |
|---|---|
| Back, Forward | step along the [chain](#the-chain). Each direction lists up to 15 places |
| New | the [New dialog](editor-scenario.md#new-maps) with Level selected. The arrow lists File > New |
| Open | the [Open dialog](#opening-a-level). A right click lists File > Open and Recent levels |
| Save, Save all | the document in front, or every one with unsaved work |
| Undo, Redo | as the Edit menu, naming the edit |
| Play, and the boxes after it | [the Play button](#the-play-button) |
| Turn on game audio | at the right, before Saves to, once a sound was saved from the level: the way out of a silent game |
| Pause, Stop, Restart | the running game |
| Rebuild the game | in the Game menu (⌘B), and under **Your build** in the Game pane, where a press stops a build that runs and **Compare** stands beside it once there is a before and an after ([engine-loop.md](engine-loop.md)). It is there while the last game's `h2` came from a cargo target directory |
| What waits on you | a restart or a reload that has to be asked for, as buttons with its words |
| Saves to | the working package ([Saves to](#saves-to)) |

A tool, its menu row and its key are one command of the catalogue, so they
are off for the same reason, which a tool's tooltip and a menu row's words in
the status bar give.

### The Play button

The button says what a press of it does, and does that. Its words, the boxes
after it, the status bar and `shell.menus` read one `Bar` (`app/play_way.rs`).

```text
 [ > Walk here      |v]  [ This Mac          v ]
 [ > Play a round   |v]  [ Living room       v ]  [ Slayer, 4 bots  v ]
 [ > Walk here      |v]  [ Living room, 43%  v ]        while it is got ready
```

| The arrow lists | Which |
|---|---|
| **Walk here** (⌘F5) | you, in the level, where the camera is |
| **Play a round** | a round of the game type in the box; on a campaign level **Play the mission**, from its start |
| **Watch the bots** | the same round with the free camera, with four bots where none are chosen |
| **Forge** | Forge, named with the map variant that is open |
| **Superbounces**, **Leave my package out** | ticks: a press starts nothing, and the menu stays |
| **Play set-up...** | the level's sandbox and loadout |

A way that is picked starts, and is the button's from then on for that level
(`play-ways.json`). F5 does what the button says; ⌘F5 is always Walk here.
**Watch the bots**, **Forge** and **Superbounces** are for this computer
only, and say so while Play goes to a device. A paused game makes the button
**Resume**.

| Box | Has |
|---|---|
| Where Play plays (`ui/play_on.rs`) | this computer, each [device](design/devices.md#from-anywhere) with how it stands, **Join a running game...** and **Link a device...** |
| What it is played as | the game type and the bots, only for a way that takes a game type |

While a device is got ready the button stays pressed in and the box fills.
The status bar says how far it is, the time left where every part was timed
before, and what happens then. The game starts by itself. **Stop** (Shift+F5)
calls it off. A narrow window shortens the box to the percentage, then to a
picture, and then puts the game's tools behind one button.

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
 |   Open package             |
 +----------------------------+
```

| Part | What it is |
|---|---|
| The name | The working package's display name. The tooltip gives its ID, its changes (each patch, and each item no patch lowers to) and where the unsaved edits go at the next Save: `3 unsaved edits → Reach BR` |
| Amber | Saves go to Unsorted and it holds changes |
| The first rows | The working package (marked), **Unsorted** and the five packages written last; the status bar says of a row `<n> changes · v<release>` |
| **All packages...**, **Open package** | The [working package's page](design/package.md), with the other packages in the order they load |
| **New package...** | Names a package in the first row or searches by name and ID for an existing one. The choice becomes the working package. **Move to a package** uses the same picker and excludes the source (`ui/package_dialogs.rs`) |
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

The bar is blue when ready, orange while a level is played, whoever has the keys,
and purple in the empty document area or while Home needs the first disc.

| Cell | Says |
|---|---|
| The hint | what the row under the pointer does or why it is off (`tips::row_said`), else the newest message, else what the pointer is over, else what the next press does (a screen's `status`), else **Ready**; while you play, the level and what you play as |
| Work | the first running task, its share and `and n more`; the tooltip lists them all. A press goes to where it shows itself. A level opening has **Cancel** beside it ([activity.md](activity.md)) |
| An error | the newest one nobody has seen; a press opens the Console, the cross puts it away |
| The screen's own | what the screen in front reports ([screens.md](screens.md)) |
| Home | the name of the disc or folder, or **No disc** while choosing the first source |
| Nothing open | in the empty document area |
| The game | one short connection state. The tooltip includes pending edits and reloads. A press opens the session menu |
| Guilty Spark's place | his picture, filled while he is in it and an outline while he is out, in every window however narrow. A press puts him away or brings him back, and a right click says how much he speaks |

The empty document area opens the command pane from its large search field. **Carry on** shows the last three levels from the recent work on Home, with their level pictures and an **Everything recent** link. **Open a level** and **New level** sit below.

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
| The product's (macOS only) | About, Restart ick, Hide, Hide Others, Show All, Quit. In the window About is in Help, and Restart ick and Quit are in File |
| File | New ▸ (New..., level from mesh, picture, picture like another, picture or sound from code, material, sound, sound or model from a file, effect, tag: [what each is made with](asset-makers.md#what-each-kind-is-made-with-makekinds)), Open ▸ (Open a level, disc or map, maps folder, package), Games, Save, Save all, Close level, Import ▸, Export ▸ |
| Edit | Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Snap to ground, Command pane.... Edit follows the panel with the keys |
| View | Back, Forward, Home (Cmd+1), World, Frame level, Frame selection, Snapping ▸, Halo 1 overlay, Sky and weather, Game text (⌥T), Review, Assistant, Layout ▸ (Fold the panes away, Lock layout, Reset layout) |
| Level | Scripts (⌥⌘S), Cinematics (⌥⌘C), Lightmaps (⌥⌘L), Forge (⇧F), Block-out (⇧B), then the World's tools as its strip has them: Select (Q), Move (G), Rotate (R), Size (S), Along its own axes (⌥X); Place (A), Path (P), Volume (V); Land ▸ (Ground (T), Paint (B), Water (W), Sky and weather (K), Skybox (⌥⌘K), Fog, Light (L), Geometry, Building); People and events ▸ (Squad, Creature, Event). A tool's row takes it in hand and brings World forward. Then Change colours together (⌥⌘R), Level picture (⌥⌘I), the level's colours and pictures ([colour.md](design/colour.md#change-many)) |
| Tag | Library, Clear tag filters, Extract, Strings, Fonts, Cursors and buttons, Menus and HUD, HUD |
| Game | **Run:** Play, Play from here (Cmd+F5), Play set-up. **Hold:** Pause, Resume, Step, Stop, Rebuild. **Where:** [Play on](design/devices.md#from-anywhere) ▸ and Bots ▸ (the window's own menu, not the macOS menu bar), Play in the headset. **Look:** Profiler, Take a picture (Cmd+F12). Then Edit, Preview in game, Game types ▸ (Game types, Skulls, Campaigns, Firefight, Siege, Rules script, Playlists for a Live admin and their files), the game switches, Start the game ▸, Pending edits, Running game ▸ (Session, Rendering, Objects), Physics, VR |
| Animate | Pose, New cinematic, Cinematic drafts, Captures (Theater's clips are inside it) |
| Tools | Check, Devices, Live account, History, Materials, Write rules, Bots and training, Settings (⌘,), Component kit |
| Window | Next and Previous tab, Close page, Close others, Reopen closed tab, Minimize, Zoom, Bring All to Front, then the panes of the page in front, each with its key (⌥1 to ⌥4). A row shows its pane and goes to it, or closes one that shows |
| Help | The guide (F1), Keyboard shortcuts |

F10 opens the first menu. With one open, the pointer over another title or
Left and Right move to that one, and a title's underlined letter picks it.
Alt with that letter opens the menu too, except where the page in front has a
key of its own on it: over a level Alt+T, Alt+V, Alt+G and Alt+L are the
level's, and those titles have no letter underlined
(`letter_taken` in `ui/native_menu.rs`).

The old ids `game-variants` and `clips` name Game types and Captures
(`catalogue::RENAMED`). Tests in `catalogue.rs` hold that no id
sits in two menus, no key is bound twice, and every id the menus had
before resolves to one place.

### Documents

The Home tab is first, and stays until it is closed.
The document strip (`ui/shell/doc_tabs.rs`) shows the open level,
its Scripts and Cinematics once they have been opened, the link pages and the
documents, in the order of [Pages and focus](#pages-and-focus). **World** is
the level's tab and carries its name. The tabs are as wide as the document,
between the panes at its sides, on a line of the accent that the front tab
joins.

| Part | Shows |
|---|---|
| Icon and name | what the document is; tabs of one name are told apart by the nearest part of their key |
| `*` | unsaved work |
| Pin | on the tab in front and the one under the pointer. A preview tab's lies on its side: a press keeps it ([Opening tags](#opening-tags)). An unpinned page closes when you go to another; the level stays until it is closed |
| Cross | closes the tab, asking about its edits. The level's closes the level |
| Tooltip | where a tag's edits land (one map, or every map that uses it), and what is unsaved |
| The arrow at the end | every open document, the hidden ones among them |

### Pages and focus

One page is in front at a time, alone or with another at rest beside it
([Two documents at once](#two-documents-at-once)). One description names it
(`app/shell/view.rs`). The first screen in `ui/screens/mod.rs` that
accepts the page draws it. The tabs and `shell.tabs` use the same page.
The body name in the API describes the destination. The shell lays
out the panes and document for every destination.

Opening a link page keeps the existing document and level selection behind
it, even if the frame has yet to draw them (`App::open_link_page`).

`App::front_page` takes the first that holds:

| # | When | Page |
|---|---|---|
| 1 | the chain is on a link page's link | that link page, Home (`home`) among them |
| 2 | a library tag is open with no tab and no level | Tag, a page of its own that shows only while in front |
| 3 | the map's tab is in front, or none with a level open | World, or Scripts, Cinematics or Sky while the level's tools are in front on that tab |
| 4 | another tab is in front | that document |
| 5 | nothing else is open | Home, or the empty window once Home is closed |

Home is a link page (`LinkPage::Home`) that opens with the window and closes as any tab. **View > Home** (Cmd+1) brings
it forward.
The rows over the page and the foot stay in place. Opening a level, a
package or a file brings it in front of Home.

| Page | Key | Body it draws |
|---|---|---|
| Home | `home` | its own page (`page:home`, `ui::screens::home`): where you were, the ways in, and [what needs an answer](home.md#needs-attention) |
| Getting ready | `getting-ready` | its own page (`page:getting-ready`, `ui::screens::getting_ready`): [the disc being read](home.md#getting-ready), level by level. Its tab opens and closes with the reading |
| Guide | `guide` | its own page (`page:guide`, `ui::screens::guide`): [the guide](design/guide.md). `guide:<page>` opens one page of it, and the tab has that page's name |
| World | `world` | the dock. First when Home is closed, otherwise just after Home. The map's tab is this page |
| Scripts, Cinematics, Sky | `scripts:<map>`, `cinematics:<map>`, `sky:<map>` (`scripts`, `cinematics`, `sky` for the open level) | their own screens (`ui::screens::script`, `ui::screens::cinematic`, `ui::screens::skybox`). They are the open level's: another level's key is refused. Each has a tab from the first time it is opened until it is closed or its level is (`Tabs::level`, `App::close_level_page`) |
| Session, Rendering, Objects | `session`, `rendering`, `objects` | one screen and one tab, opened at that part: [the running game](design/running-game.md) |
| Devices | `devices` | its own screen (`page:devices`): [Devices](design/devices.md) |
| Games | `games` | its own screen (`page:games`): every disc and folder of maps, what is converted, and what failed ([Games](design/games.md)). `imports` names it too |
| Bots and training | `training` | its own page (`page:training`): [a clanker's training](design/training.md), and the open level's matches and superbounces |
| Pose | `pose` | its own page (`page:pose`): the [Rig](design/rig.md) screen |
| History | `history` | its own page (`page:history`). The earlier keys `git` and `review` also open it. |
| Package | `package:<id>` | the [package's page](design/package.md). The keys `packages` and `changes` open the working package. |
| Make | `make` | its own page (`page:make`): [pictures like another, and pictures and sounds from code](asset-makers.md#the-make-page) |
| Clouds, Keyboard shortcuts, New picture, Generate lightmaps, Settings, Component kit | `clouds`, `shortcuts`, `new-asset`, `generate-lightmaps`, `settings`, `kit` | its own page (`page:<key>`): the tool in the document ([Tool pages](#tool-pages)) |
| VR | `vr` | its own page (`page:vr`): the [VR](design/vr.md) screen |
| Captures, Strings, Fonts, Cursors and buttons | `films`, `strings`, `fonts`, `controls` | their own screens |
| Textures | `textures` | the World with the open level's pictures over it, as Structure > Textures opens them ([Level textures](design/level-textures.md)). No page of its own: the World is in front. Refused with no level open |
| UI, HUD | `ui`, `hud` | their tool's document tab, open with no screen or HUD in it |
| Playlists, Skulls, Campaigns, Game content | `playlists`, `skulls`, `campaigns`, `game-content` | a tab of its own, open with nothing in it until it is closed |
| Game content | `game-content`, or `game-content:<origin>` for the game types from one place (`built-in`, `example`, `package`) | the Game setup document's list (`game_setup.hub`). Closing it hides it, with no prompt |
| The game type page | `rules`, or `game-type:<game type>` (`game-type:Slayer (built in)`) | the script editor and its Script, Variants and Map setup lenses. One tab; another game type replaces the script through Save, Discard or Cancel (`App::rules_replace`) |
| An item | `tag:<group>:<path>`, `package:`, `item:`, `voice:`, `forge:`, `film:<path>`, `shot:<path>`, `clip:<in>-<out>:<film>` | the tab or page the item opens in: a tag's tab, a Forge variant's, Captures for a film, a shot or a clip |
| A document | its tab's key | its own screen or the shared document screen |

**Link pages.** A link page is a page a chain link opens with no document
tab of its own (`LinkPage`): `game:vr`, `game:session`, `game:rendering`,
`game:objects`, `devices:builds`, `films:`/`film:`/`shot:`,
`text:`, `font:`, `pose:`, which the menus, `pose.open` and
`shell.open` open, and the tools' `tool:<key>`. A face or pixel pick
(`game:face/...` or `game:pixel/...`) brings up Inspect in the World.
Following a live object or render pass opens Objects or Rendering.

Home is in the document list from the start until it is closed. Each other link page joins the strip the
first time its link comes to the front (`App::sync_pages`). Selecting
its tab returns to the link it was left on.

Middle-click or **Close page** removes an unpinned link page. When it
was in front, Studio shows the front document, then the newest remaining
link page, then Home if it is open (`App::close_link_page`), else the empty
page. Closing the last tag or tool tab with no level open does the same.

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
| Help > Keyboard shortcuts (Cmd+/) | `shortcuts` | a keyboard, a tree of places and searchable commands grouped by place. Record keys and resolve clashes in the row. Undo or restore defaults from the toolbar menu. Cmd+/ again, Escape or Close closes it |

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

**The Assistant stays out from page to page.** Opening a tag or going to
another page keeps its pane in front of the others in its place, the Preview
included (`Shell::carry_assistant`). It goes behind when the person picks
another tab there, or puts it away.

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
| The front tab closes | the most recently used tab left open, then World; with neither, the empty page |
| A tab behind the front closes | the front stays |
| A tab closes while Home is in front | Home stays in front |
| Home closes | the most recently used tab left open; with none, the empty page |
| The unsaved-changes prompt is cancelled | nothing changes, the history included |

**Closing.** Every tab has a cross, Home too. The cross on World closes the level. Middle-click, the cross
and **Close page** close the others (`ui/shell/doc_tabs.rs`). **View > Home** brings Home back.
**File > Close level** closes the level after checking for unsaved
edits. Agents close the level with `shell.close {doc: "map"}`.

`shell.close {doc: "scripts"}`, `"cinematics"` and `"sky"` close those tabs of the open
level, and `"home"` closes Home. Closing `world` through `shell.close` is refused.

A setup tab asks first in the pending-edits
list (Save and close, Discard, Cancel), named in it ("closing the Skulls tab"),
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
| A Halo 2 level | yes | the picture as it was last drawn, or one ick draws from the World's camera when there is none yet: its camera, keys and tool are one for the window |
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
| Keyboard shortcuts | `shortcuts` | Help > Keyboard shortcuts, Cmd+/ | none |
| New picture | `new-asset` | New > Picture > Continue, `asset.new.open` | `new_asset.form.open` |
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
- **The page.** The document tab names the tool. Generate lightmaps
  also has a [page head](design-standards.md#page-head) describing its queue.
- **State.** A tool's state is the app's, so its tab comes back as it was
  left, and closing it loses nothing: no tool page asks before it closes.

What stays a modal asks a question and blocks: Save, Discard or Cancel; a
destructive confirm; a one-field prompt (Rename, Save to scenario); a pick
from a short list (a tag, a colour, a variant to start from); and the OS
file picker. Each is centred and can't be dragged
([design-standards.md](design-standards.md#views-are-anchored)).

### Docking

`ui/shell/chrome.rs` uses the [kit's Dock](component-kit.md#containers)
to take the title, menus and toolbar from the top of the window. It passes
the remaining `Area` to the frame. The status bar and the strip of panes
put away take their space at the bottom.

Round the document of every page there are four places for panes.
`ui/shell/places.rs` divides the space using the sizes kept in `app/panes.rs`.
`ui/shell/docks.rs` draws the panes and `ui/frame/rect.rs` pins each window
to its `Area`. Nothing floats, and there are no layout presets.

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

What is put away at the left has its names down the window's left edge
instead, reading downwards.

| Whose panes | Which | Move |
|---|---|---|
| The screen's | what its [`panes`](screens.md#the-trait) lists | to any place |
| The window's side | Level while a level is open, Library, Package ([screens.md](screens.md#panes-several-screens-have)), in that order. On a package's own page Package lists them all | to any place. They are on every page, and are put away but never closed. The left is put away for two places apart: Home, where it starts away, and every other page, where it starts open (`Panes::layout`). What is put away or kept open by hand in one holds there, and the session keeps both |
| The window's own | Problems, Output, Changes, Limits, Review, Console and Chat ([The panes at the foot](frame-content.md#the-panes-at-the-foot)) | they stay at the foot of every page, and one closed is closed on all |

Panes of one place share it as tabs at its foot. A tab has a badge with the count of what waits in it. The panes there is no room for are listed by the … at the end. A place with no open pane
takes no room, and the document takes it.

| To | Do |
|---|---|
| Size a pane | Drag the grip on the edge facing the page. The line brightens and the pointer shows the resize direction. Double click gives the pane its usual size. For the keyboard, choose **Resize pane** in its menu, then use the arrows or Return to restore the usual size |
| Move a pane | drag it by its title: a guide shows the sides it can dock at, and the place lights before you let go. Its menu has the same places |
| Fill the window with it | double click its title, or **Fill the window**; the same again puts it back, and so does going to another part of the page |
| Put it away | The upright pin, **Put it away**, sends the panes at that place to the window's edge, as words over bars |
| Look at one put away | Press its word to slide it out over the page. Escape or a press on the page puts it away. Output stays in view while it shows running work. Chat brings the assistant to its own place instead |
| Keep it open | Press the sideways pin, **Keep it open**. The drawer docks at its edge and the page makes room for it |
| Close it | the cross. The **Window** menu brings it back where it was. Level, Library and Package have none |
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

Each screen keeps its own arrangement in the session (`Panes`), including
the size of each pane, which is in front, and what moved, closed or was put
away. A drawer can grow from 80 points to the room inside the window bars.
It keeps its size when closed, docked or reopened, within the room available
at its edge. Pages without a screen of their own share an arrangement.

The window keeps the size of each foot pane and which one is docked
(`Frame::drawer`) across pages. A window nobody has arranged docks Problems
when the first document opens (`Panes::fresh`). **Reset layout** restores
that arrangement. **Lock layout** disables resizing and moving panes.

Docked panes and drawers use the same `ui/kit/pane.rs` splitter.

`layout.get` reads the [pane layout](agent-api/agent-api-workspace.md#layout).
`shell.panel {panel, pinned?, size?}` pins, puts away or sizes a named pane.

### The World's dock

The World is the document of an open level. Its Level pane holds the
searchable tree. Select a row to see its fields in Properties. A picked
face or pixel opens Inspect without changing the tool in hand. Moving
Inspect to another place keeps it there for the next pick.

A [raw Halo 1 map](frame-world.md#a-halo-1-map-read-from-its-source)
shares the World's layout and camera controls. Its Level, Properties,
Geometry, Characters and Camera tracks panes read the source.

| Document | What shares the window |
|---|---|
| Structure | The tag's tools and panes. **World beside** offers the level picture in a World pane |
| Sound, music and dialogue | The Sound screen's tools and panes. The whole tag menu opens Form, Bytes, Changes and Running game |
| Forge with a level | The picture in the document and the variant in a Forge variant pane |
| Forge without a level | The variant in the document |
| Source item | The item in the document |
| Unrecognised address | An explanation and a Home action |

`ui/frame/docking.rs` supplies the document for routes with no dedicated
screen. All use [Window](#menus) to show and hide panes.

### The session and a safe start

The window records its open pages, layout and views in
`<data>/studio/session.json` (`App::restore_snapshot`, `app/restore.rs`).
It writes on quit, before a relaunch and after changes when the periodic
checkpoint is due. A bad record is logged and the last readable copy
backs it up.

A plain launch opens [Home](home.md#what-is-in-front-at-the-start) with the
workspace behind it. A restart the person asked for goes back to the page
they were on. An explicit document on the command
line opens that document. A process that ended unexpectedly leaves
`running.marker`. Studio reports the interruption and attempts recovery.
After two failures with the same workspace, Home shows with the default
layout and holds the record. **Carry on** checks it before opening it.
**Start safe** leaves Home open and sets the record aside for **Reopen** or
**Forget**. Until another document opens, the held record stays on disk.

See [Updates and restart](update.md#the-workspace) for the records,
checkpoints and browser behaviour.

## Controls

The rows over the page, the foot and every [screen](screens.md) are drawn from
the [component kit](component-kit.md). The standard specifies their colours, states and dimensions. [Studio design standards](design-standards.md)

| Kind | Meaning | Kit part |
|---|---|---|
| Breadcrumb, tab, segmented control | Follow a path or choose a view | `form::crumb_row`, `tabs::DocTab`, `tabs::segmented` |
| Action | Perform the named verb immediately | `ghost` on bars, `primary_action_off` for the scenario run command, `action` in forms |
| Menu | Open a list | `menu::rich::menu`, `field::Combo` for inspector values |
| Rich menu | A menu of commands, settings and options, each row with its icon, title, explainer and shortcut ([Menus](design-standards.md#menus)) | `rich_menu`, `rich_rows`, `rich_row`, `rich_tiles` |
| Picker | Open a dialog or placement chooser | `picker` |
| Status | Read the current state | `readout` |
| Toggle | Turn a setting on or off | `toggle`, `switch` |
| Tool | Select a viewport editing tool | `named_tool`, `tool` |

A label cut to fit ends in **…** (`overlay::fit_text`), with the whole
text as its tooltip; the gate reads it as cut, not as a picker.

| Rule | |
|---|---|
| One lens | a segmented control of one option is not drawn (`tabs::segmented`): a lone lens is no tab bar |
| Off actions | an action that cannot be done now is greyed with its reason in a one-line tooltip (`button::action_off`), as **Duplicate** and **Delete** in the placement picker with nothing picked |
| Say it once | the map tab names the level. The Scenario tab names its job and Properties identifies the selection. A level's own node says `this level` without its origin `level` (`place_facts`) |
| World text | overlay text stays inside the picture and clears adjacent labels. Scale guides stack their labels with leader lines |
| Off options | a segmented option that cannot be picked is greyed and says why in a one-line tooltip (`tabs::segmented_all`, `Some(reason)` per option) |
| Row menus | a row with many commands has one **Filter v** or ellipsis menu, not a run of inline words: the field panel's filters are one **Filter** menu beside its search, and a list's commands one ellipsis menu on its hovered line ([tag-editing.md](tag-editing.md#lists-blocks)) |
| Names | fixed controls have distinct names. Breadcrumb labels come from the project and their position gives them context |
| Actions | keep commands out of navigation groups. The list of open documents follows the tabs; the level picker is the toolbar's **Open** |
| Tag tools | view tabs, with a picker at narrow widths. A tag's title band groups name and actions, path and edit destination above its lenses ([tag-editing.md](tag-editing.md#the-tag-sheet)) |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip. The library with a class chosen and command-bar results of one kind leave it out; the Outliner's rows carry their tag as faint meta instead |
| Folded rows | unnamed placements of one tag are one row, `cooke_cutter_1x1 ×11` (`outliner::folds`); its chevron opens it to the numbered placements, and a click on it selects them all ([The Level pane](#the-level-pane)) |

The UI gate and frame shots run `audit::check`.
They check that labelled chrome uses a control kind, follows that kind's
marks, and has a distinct name.

The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its source and name (`here-h1-beavercreek`, `here-ce-3fa2-mymap`), as two games share names.

**File > Open**, the toolbar and Cmd+O share a search and preview
dialog (`ui/chain_row.rs`, `chain_row::maps_popup`). Up and
Down change the preview. Return or a double click opens the selection.

| List | What opens |
|---|---|
| Levels | A game selector filters the catalogue. It starts on the game of the open level, else of the one opened last, else Halo 2. A search the game shown has no match for names the other games that have one, each a button that shows them. A source to import whole follows the levels. Levels retain their edition and kind. Each file stem has one row per game, preferring installed sources, then the disc folder, then manually opened sources. A missing import offers **Import** or **Import and open**. Locked entries give the reason. |
| Tags | Tags of the displayed level, by name, path or group. The tag opens through its asset editor. |
| Packages | Local packages, packages for the open level and packaged levels. **Open package** selects this list. |
| Recent | The last levels whose source is still available, newest first. Choose **Recent levels** from the Open arrow to start here. |
| Browse | The disc and folder commands start here. Choose or drop a disc image, map or folder. Check the path before opening it. Stop cancels a read and a failed read leaves the path editable. |

The searchable list and resizable preview use the level's own picture
and description when available. The VR scene picker keeps its host
levels, excludes shared files and offers **Content stage**. **Close
level** returns to Content.

In a browser, **Open** uses the disc or folder, local packages and the
remembered source. The browser chooses external files.

## Opening a level

The level viewport frames the open map and takes the full height of its pane.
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

The [opening view](loading.md#opening-camera) uses a clear player start or
an authored [camera point](cinematics.md#camera-points). The viewport
keeps this pose on resize and switches to free controls on camera input.
Placement-only levels without a camera fit the pane until the user moves
the view. The Level pane marks the point actually used with **Opens here**.

**Frame all** and **Frame level** (Home) fit the play bounds at yaw 45
degrees and 35 degrees down, with the corners at 92% of the picture
(`App::frame_level_camera`, `camera::fit_bounds`). `Session::play_bounds`
uses the structure or the placements when their box is over twice as
narrow. Around the level the backdrop is the
map's fog colour when it has fog ([editor-scenario.md](editor-scenario.md),
"The map's sun and fog"). The
picture runs flush to the pane's left, right and bottom edges under a 34 pt
strip (8 pt in, 4 pt above and below its row).

Cmd/Ctrl+F searches the [Level pane](#the-level-pane). In World, Tab takes
**Geometry**. Its **Level structure** pane lists clusters and instance
definitions with face counts. Click to browse, double-click or press Return
to work on one part. [The Geometry tool](bsp-editing.md#the-geometry-tool)
describes the stage, the operation rail and Wrap.

**New tag** in the Library creates a tag source scoped to all maps.
**New level tag…** (⇧⌘N) scopes it to the open Halo 2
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
| The tool's own, right | Place, Water, Sky and weather ([light-lens.md](light-lens.md)), Light: in front when the tool is taken |
| Block-out, Firefight, Siege, Playtest, Physics, right | Each while it is in front |

| Document | Holds |
|---|---|
| Scripts | The map’s scripts in a central document with an outline and source |
| Cinematics | Cutscenes, timelines, camera points and playback. **Drafts** opens shot authoring |
| Sky | The [Skybox](design/skybox.md): what is in the sky, from the level and from outside, over the day |

The central document strip keeps the level available beside open tags.
Scripts, Cinematics and Sky use the document area, each in a tab from the time you
open it (**Level > Scripts**, **Level > Cinematics**, **Level > Land > Skybox**). **World** returns to the level. **Devices** stays available on Home and displays the active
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
| Ground | A level with a ground sheet has a row for it, with its size. A click takes the Ground tool. A level without one lists Ground under **Not used here** |
| Structure | How many faces it has, counting what was put in and taken out since the level opened (`App::structure_faces`) |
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
| Pieces Objects Tags v|                           |
| [ search ]           |                           |
| v Weapons            |                           |
|   v Sniper rifle     |                           |
|       Weapon         |                           |
+----------------------+---------------------------+
```

| Rule | Behaviour |
|---|---|
| Pages | It stands beside every page, with Package after it, and Level before both while a level is open. On Home the side starts folded to the names, and what a command brings out there goes back when Home does. Closing it puts the left side away: its names stay down the window's edge, and a press on one brings it back. Cmd+L and **Tag > Library** do too |
| Width | 240 pt; a drag on the gap beside it sets it, a double-click gives the usual one back. The session keeps it with the page's layout (`app/panes.rs`) |
| Sides | **Pieces** lists what the World places, [**Objects**](design/tags.md#objects) groups objects and their parts, and **Tags** lists the tags. The [art bible](visual-bible.md) offers cards and articles where installed |
| Tags of | Beside Tags. A narrow pane puts Objects in the filter menu, then folds the sides to a single choice. **All levels**, **Changed** (the tags edited here or changed by a package of your own), **Favourites** and, with a level open, **This level**. A tag a package that ships with the game changes has that package's name on its row and does not count as changed |
| Filter | Objects offers **In this level** or **All levels**. Tags offers **By folder** or **By class**, and during a search, **As a list** and **In folders**. A class, origin or level filter lights the tool. **Go to the open tag** reveals its row. **Read the tags again** refreshes the list |
| New tag | In the Tags filter menu. Makes one beside the tag picked. Held, right-clicked, or Down on it, it lists every row of **File > New** |
| Narrowed | A line over the list says how many tags match, with **Show all**. Nothing narrowing it, there is no line |
| Drag | A tag's row goes onto a reference field, a list's header, the World, a Cinematic or a package |
| Right-click | The [row's menu](design/tags.md#library): open, uses, copy, take out, favourite. **What uses it** opens the tag with its **Used by** pane in front |
| No tag tree | The list says so, with **Set up tag library** |
| Tag with no tab | A tag opened from the Library with no level and no tab shows as the `tag` page, in the strip only while in front |

**Objects** keeps the last five opened under **Recent**. Open **Weapons**
and **Sniper rifle** to see **Weapon** and the rifle's parts. Hover to see
the model, name and levels. **Shared with others** counts the owners of each
tag and starts closed. Search opens matching branches until cleared.

Each tree row takes one line (`kit::row::Row`, 20 points) with its class's icon
(`ui/tags/class.rs`), its name (`warthog`) and its kind (`vehicle`) at the
right. Class folders already say the kind. Flat search results use the file
name and show the folder at the right. A folder has the
number of tags under it there. A changed tag has a `*` after its name, and a
tag that cannot be written is dim.

A class is named from one table (`crates/tools/tag-document/src/kinds.rs` `GROUP_WORDS`, through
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
to inspect a converted store. Open a result to bring it into the current
level. The Bring dialog picks a donor level and counts its dependencies
before writing a take. A blocker prevents the
write. The picker for an existing reference lists tags available in the
current map.

The Library's tree and its search results, the rows of Used by and Uses,
a model's Materials and reference fields share one card (`ui/tag_preview.rs` `Card`). A row calls
`preview::offer` (or `offer_keyboard` for a list's own cursor) and the command
bar's draw, which runs after the windows each frame, shows it beside the row. It
takes no focus or clicks.

| When | The card shows |
|---|---|
| At once | Name, type, game, literal path, then where it is in one line (`tag_preview::place_line`): how many maps hold it and whether the shown map, the one the scope chip names, is one (`In 32 maps, not 00a_introduction`); for a picture or a sound, its slot at its final size with a skeleton in it ([Preview slots](design-standards.md#preview-slots)) |
| After 0.27 s (`PEEK_DELAY`) | The draft bitmap or a framed model ([in Studio light with Auto brightness](level-lights.md#the-light-of-an-objects-picture)), fitted in a 320 by 240 slot, or the waveform in a 56 pt band (its length and `Space plays`), fading in over the skeleton a frame after the delay. A tinted decal or a particle render for `effe` and `prt3`. A shader on a ball, drawn by the game's own passes in the level's light; one with no pass that draws there, as a particle's, shows the texture it uses and says so. A legacy particle can show a labelled source bitmap |
| Space on a tag, outside an active field | Holds the same card beside the pointer, opening its preview immediately. Space again or Esc closes it |
| Space on a hovered sound | Plays or stops it (and does not peek). Leaving the row stops it. Space typed into a search box does not audition |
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
Several tags open as several tabs. A tag's tab carries its class's icon and file name (`warthog.vehicle`), and
its tooltip the scope of its edits (`App::tab_scope`) ([tag-editing.md](tag-editing.md#the-tag-sheet)). `shell.tabs`
answers `preview` and `scope` per tag tab, and `shell.open {tag, preview}`
opens a tag in the preview tab ([agent-api.md](agent-api/agent-api.md)).

Every open that puts a tag in front (a Browser row, Go to, `shell.open`,
**Open as Tag data**) selects its document as a tab click does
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
