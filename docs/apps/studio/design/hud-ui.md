# Menus and HUD

Status: Built, in the desktop window and, but for what [In the browser](#in-the-browser) lists, in the browser. One page for every
screen a player sees: the game's menus (`wgit`), our own screens, the HUDs
(`nhdt`) and those of packages (`hud:`).
Code: `crates/apps/studio/src/app/menus.rs` (`Menus`, `MenusAction`), `crates/apps/studio/src/app/menus/kit.rs` (`IconTo`), `crates/apps/studio/src/app/menus/parts.rs` (`OnScreen`), `crates/apps/studio/src/app/ui_screens/edit/ours/parts.rs` (`Kept`), `crates/apps/studio/src/app/ui_screens/kit.rs` (`Grounds`), `crates/apps/studio/src/ui/screens/menus/mod.rs` (`Menus`), `crates/apps/studio/src/ui/screens/hud/` (`Hud`, the Design view), `crates/apps/studio/src/ui/kit/flat.rs` (`Flat`), `crates/apps/studio/src/app/pieces.rs` (`Piece`, `Check`, `Board`), `crates/apps/studio/src/app/shapes.rs` (`Shapes`, `Sheet`), `crates/apps/studio/src/app/hud.rs` (`HudTool`), `crates/apps/studio/src/app/hud_doc.rs` (`App::hud_follow`), `crates/apps/studio/src/app/package_hud.rs` (`PackageHuds`), `crates/apps/studio/src/api/menus.rs` (`menus.*`), `crates/tools/hud-edit/src/session.rs` (`HudSession`).
Tests: `ui::screens::menus`, `ui::screens::hud`, `ui::kit::flat`, `app::menus`, `app::ui_screens::kit`, `app::ui_screens::edit::view`, `app::ui_screens::edit::ours::parts`, `app::pieces`, `app::shapes`, `app::hud`, `app::hud_doc`, `app::package_hud`, `headless::hud_screen_shots`, `crates/tools/hud-edit/src/tests.rs`, `crates/tools/hud-edit/src/shapes.rs`, `crates/tools/hud-kit/src/pieces.rs`.
Switch: none.

```text
 [Flow|Screens|Design] | snap outlines measure layers | copy delete   Preview settings fit 1:1
+-----------+--------------------------------------------------------------+--------------+
| Screens   | Preview settings                                      P G A | Properties   |
|  Main menu|--------------------------------------------------------------|  what it says|
|  Lobby    |      . . . . . . . . . . . . . . . . . . . .                 |  place, size |
|  HUD      |      .  +------+                           .                 |  margins     |
|-----------|      .  |shield|<- 24 -> +-----+           .                 +--------------+
| Pieces|Kit|      .  +------+         |radar|           .                 | State        |
|  Pictures |      .                   +-----+           .                 |  shield 60 % |
|   shield  |      . . . . . . . . . . . . . . . . . . . .                 |  rounds 36   |
+-----------+--------------------------------------------------------------+              |
| Checks | Animation | Strings | Placement                                 |              |
+--------------------------------------------------------------------------+--------------+
```

| View | Shows | Page |
|---|---|---|
| Flow | Which screen a press goes to, as a map of them all | [menu-flow.md](menu-flow.md) |
| Screens | The one picked, large and as it moves, beside the others of its place | [ui-screens.md](ui-screens.md) |
| Design | The pieces of the one picked, to move and change them | This page |

The three have one selection, one list at the left, one Properties and one
[preview bar](#the-preview-bar). The page keys `ui`, `hud` and `strings` all come
here: `hud` to Design on the level's HUD, or to the pictures of every HUD when
there is none, and `strings` to the [table at the foot](strings.md).

A **piece** is one thing the picture draws that a tag or a screen file has an
entry for: a picture or a text of a HUD; a text, button, picture or list of a
menu. Both kinds are one list of pieces, so the picture, the tree, the keys and
the snapping are the same for each.

## Screens

The list at the left has every screen and HUD by where a player meets it
(`app/menus/places.rs`): Main menu, Lobby, Campaign, Forge, In game, HUD, and
Samples for what our screens are made of. **Show all** expands just that group.
Search includes every row, and an external pick reveals its row.
A press picks one, a double press opens
it in Design. Picking one anywhere opens its place here and goes to it. With one
open, **Pieces** stands beside the list, and **Kit** has what a screen can be
[made of](#kit).

The picture of a screen is made the same way in the list, the flow and the large
one (`app/menus/seen.rs`): at the size, in the words and at the moment the preview
bar and the timeline say.

## The preview bar

All three views keep the preview settings when the selection changes. The bar
shows Size, Split screen, Language and Words or String IDs as space permits.
**Preview settings** holds the remaining fields. Play appears on menus.
Safe area and All sizes stay on the bar.
The Design bar picks the picture to compare. When the bar is narrow, the choices are in **Preview settings** beside Fit.

| Part | Does |
|---|---|
| Size | The window everything is drawn in: 4:3 480p, 16:9 720p and 1080p, 21:9, a phone, a browser window, a headset panel, or your own. The picture's right edge drags to any width |
| Split screen | 1 to 4 players. A HUD is drawn for one of them. A menu takes the whole screen, and says so |
| HUD position | On a wide window, Edges or Centred. It changes the preview |
| Language | The words: one of the nine languages of the game's tables, **Longest** or **Stretched** |
| Text mode | The words, or the string ID of each text in its place |
| Play the menu | [Play](#play) |
| Safe area | What every television shows of a menu, and where a HUD is held |
| All sizes | [Every size side by side](#sizes) |

An entry of Size, Split screen or Language with a warning has a fault that the
one shown has not ([Faults in red](#faults-in-red)).

## Words

| Shown | Is |
|---|---|
| Longest | Each text in the language it is longest in |
| Stretched | The English drawn out as long as a translation may be |
| A language with texts and no font | A line under the bar says so. Letters it lacks are boxes |
| A language the disc has no words in | The texts stay in English, and the line says so |

The Settings sample reads Player Profiles and Game Variants from the menu's
string table. Its picture and checks use the same caption font and scale as
the game ([Font ids](../../../extensions/game/ui-screens.md#font-ids)).

A double press on a text, or Return, types over it in the picture. The words go to
its string in the language shown, wherever that string is drawn, as a draft that
Save writes ([strings.md](strings.md#what-is-typed)). A text of a screen of ours is
written to its file.

In Properties a text has its string ID with the picker, **What it says** in all
nine languages, **Also drawn on**, and the button pictures as pictures.

## Sandbox HUDs

The Sandbox mixer labels the AI characters row **No squads** when the
open level's source has no squads to recast.

| Control | Action |
|---|---|
| Halo, Halo 2, Halo 3 | Open the player and current weapon panels from the imported level. Each HUD has its own editing session. |
| Pieces | Select a widget in the list or picture. Drag or use arrows to move it. Shift moves ten pixels. Properties edits the selected widget. |
| State and Behaviour | Hit and Recharge play on all three HUDs. Pause or drag the playhead to inspect a piece's visibility and values. Stop restores the manual inputs. For Halo's original health meter, the samples show Full or six, four or two lit segments. |
| Follow | In Design, read shield and health as they change in the paired game. Turn Follow off or leave Design to return to the hand-set values. Rounds and grenades stay editable. |
| Hold in game | Show the State preview values in the paired game's HUD. Release or leave Design to restore the game's values. The player's state stays unchanged. |
| View | Choose the window size, one, two or four players, language, word treatment and panel. On a wide screen, Edges follows the window sides and Centred keeps the HUD in a central 4:3 frame. |
| Now, Before | Show the draft or the HUD and weapon art from the opened level. Hold B over the preview to see Before temporarily. |
| Game, Difference | Design and Weapons use one capture of the paired game on the open level. Difference compares against Now when the pictures have the same size. Press Game again to take a fresh picture. |
| Weapons | Pick a weapon in the left tab. In Now, drag inside the inset to move the picture or pull a corner to size it. |
| Picture | The pane heading names the held weapon. Turn the model, adjust lines, size and position, or choose authored art where available or a local transparent PNG. Same in all three HUDs links the fitting. Reset restores the import fitting. |
| Compare | Hold the same weapon and state in three views. Pick a matching piece and drag it onto another view or use Copy. Look takes artwork, mirroring and sequences or fonts. Whole piece also takes placement, behaviour and references. |
| Save locally (also Save, ⌘S) | Keep field changes, named references and picture settings in `studio-huds.json` in the local tag store. The next store build reads them. Only a supplied PNG's alpha mask is stored. Save reports failures in the status bar and Log. Until it is saved, the edit is a row of the unsaved list, which closing ick asks about. |

The desktop entry is `Hud::tools_after`. The screen lives in
`crates/apps/studio/src/ui/sandbox`. It builds player and weapon tags through
`workspace::level_sandbox::build_hud_file`. The scene behind the widgets is
the open level's picture across all three HUDs where available. A plain preview background takes
its place otherwise. The browser has no imported store for this switch.

Copy binds artwork and shaders by group and name. A missing counterpart,
dependency, incompatible sprite, animation block or a shield move that would
detach health stops the copy before it changes the destination. An accepted
copy is one undo step. Compare uses the same fitting as the Weapons tab.

See the [agent calls](../agent-api/agent-api.md#sandbox-and-hud-design)
and [game boundary](../engine-needs.md). Hit and Recharge use local examples.
Holding an actual frame from the running game needs the game's effect clock
and active inputs.

## Which HUD

The page key (`shell.open {page: "hud"}`) and the menu's row go to the open
level's HUD: the one last shown, else the player's
(`masterchief`), else the first a player or a biped names. It is that tag's own
tab, so its Undo, its save and its history are the tag's
(`App::hud_level`, `App::open_page`). The HUD tab sits beside **Menus and HUD**.
The first drawing selects the first visible piece of the edited HUD. Clearing
that selection keeps Properties empty until another pick.

**HUD**, in the list at the left, has every one there is. Without a level or a
map opened in this pane, asking to design a disc HUD selects it in Screens.
The picture explains that it needs a level. **Open a level** or Return goes
to Home. The HUD is picked but no document is open. A different pick clears
that message. A preview never keeps an image from a different screen while
its replacement loads.

| Rows | A press |
|---|---|
| The HUDs of the map shown, by who uses them. A star is a change that is not saved | Shows it |
| The other maps of the disc, and the packages, in folded groups | Opens the map on this page. The open level stays as it is |
| **Back to** the level, while another map is shown | Closes that map and goes to the level's HUD |
| **New HUD tag**, beside the search | Starts one in a package of yours |

A map opened here is the page's own (`HudTool::own`). It has the page's tab, one
history for all its HUDs, and **Save map as**, which writes the map with the
changes to another file. Its pieces are moved and changed; adding and taking away
needs a level. A HUD of the level is not drawn while such a map has unsaved
changes.

**Placement** opens at the foot of HUD Design and compares the selected piece at 4:3, 16:9 Edges, 21:9 Edges and
21:9 Centred over the level backdrop. Choose a picture to try its size and position. The three stored
offsets belong to player splits. No comparison changes them. A hidden piece
has an outline. Right-click a comparison or press Shift+F10 for **Placement rules**.
Each rule says whether it was read in the game’s code, seen in the game or assumed
(`hud_edit::place::RULES`).

## The picture

It is Studio's own draw at 640 by 480, the size the game lays a HUD and a menu
out at. A HUD piece has a place for each split screen, and an edit is of the one
shown. A menu has one.

A level HUD in **Now**, **Before** or **All sizes** uses a still of the open
level. On the desktop, with no level open, Studio renders the level the disc's
HUD gallery uses. The first level frame can appear while the sky finishes.
The level render works without a paired game. Studio crops the still to fit each view and draws the HUD
over it. A plain background carries the HUD while the render is unavailable
and the picture says why. **Chequer background** or H switches between the
level and the chequer.

In **Now** at a single size with the layers together, **Game backdrop**
takes one clean still from the paired game playing the HUD's level. Studio
hides the game's HUD for the capture and restores its setting. Another press
returns to the level render. Game and Difference keep their own captures.

| Over it | Is |
|---|---|
| The dashed frame | With **Safe area** on, the HUD anchors or menu safe area. Its label sits above a single picture |
| Thin boxes | Every piece, with **Outlines** on. A warning's are yellow, one the state does not draw is faint, and so are those of a HUD drawn with it |
| Bright boxes | The pieces of the check under the mouse |
| Red | [A fault](#faults-in-red), with by how much |
| Accent box | The piece picked, with eight grips where it can be sized |
| The dot and its line | On a HUD piece: the corner it is held to, and how far it is from it |
| Accent lines through the picture | What a drag has snapped to |

| Size | Points |
|---|---|
| The picture | 640 by 480 at 100 %. Menus fit up to 100 %. Manual zoom spans 25 % to 800 % |
| A grip | 7 across, 14 to hit |
| Snap | 6 points on the screen, whatever the zoom |
| State | 364 high for a HUD, 232 for a menu |

| Gesture | Does |
|---|---|
| Click | Picks the piece on top. Again on the same place picks the one beneath |
| Click nothing, Escape | Picks nothing, but one of a package's stays picked. Escape in a drag puts the piece back |
| Drag | Moves it by whole pixels. Shift keeps it on one line, Command does not snap |
| Drag a grip | Sizes it, where the tag has a size for it |
| Double click, Return | Types over its text; a picture opens |
| Option held | Measures from the piece picked to the one under the pointer |
| Right click | Copy, delete, hold to another corner, put back. A picture is made again, or another added to its bitmap |
| Wheel, pinch | Zooms on the pointer |
| Middle drag, Space drag | Pans |

A drag snaps to the edges and middles of the other pieces, to the frame and to
the middle of the picture. A drag is one step of Undo, and so is a run of one
arrow held down.

On a menu, Measure traces the left and top of the selected piece. With no
selection it shows the design guides. Margins are measured from the containing
panel and open under **Margins**. A fixed bitmap has one **Size** readout.
Typing edits the source words even in Stretched or String IDs.

### What can be moved and sized

| Piece | Moves | Sizes |
|---|---|---|
| A HUD's picture or text | Yes, in pixels from its corner | No: a picture is as big as its image, a text as its words |
| A menu's text or button | Yes | Yes |
| A menu's picture or list | Yes | No: the tag has a point for it |
| A menu's title | No: the game places it | No |
| Anything of our own screens | Yes | Yes, but not a row of a list |
| A text or picture of a package's HUD | Yes, in pixels from its corner, in the shapes it is drawn in | No, as a HUD's |
| A package's message, prompt, banner or mark | No: the game places it | No |

What can't be done says why in its tooltip and in the status bar.

A menu of the game with a 3D scene behind it draws the scene part by part as it
loads (`App::menu_scene_step`), and says so on the picture until it is whole.

## Sizes

**All sizes** in the preview bar, or A, shows the screen in every size of window side
by side, and a HUD in each as one player, two and four see it. It is the drawing as
it is **Now**.

For a HUD each window has one row. The columns line up across rows,
from full screen to half and quarter screen. A menu takes the whole screen,
so its windows sit two to a row. Captions sit below their pictures, including
the name of the safe area when only one picture is shown.

| In it | Is |
|---|---|
| The dashed frame | The safe area of that cell: where the game keeps the HUD's corners in it. Its name is the shape's |
| A press on a piece | Picks it in that shape. That split screen becomes the one that is edited |
| Drag, arrows, the menu | As on one shape. A piece moves in every cell of the same split screen together |

A piece has one place for each split screen and none for a wide window. What
decides where it goes on one is the corner it is held to: change **Held to** in
Properties, or **Hold it to** in its menu, and it stays where it is at 4:3 and
goes with the other corner on a wide window. The five the game reads are all that
are offered. What it would take to have more is in
[Unfinished features](../../../unfinished.md#huds-and-menus-on-wide-windows).

`superbounce-all` is drawn in full screen alone, so it has one cell a size. So has a menu,
which has no split screen and no corner to be held to:

| A menu | In a wide window |
|---|---|
| Its pieces | In the 4:3 box in the middle, where the game keeps them. They are picked, moved and sized there |
| The background of a screen of ours | Out to the edges, stretched as the game stretches it |
| The background of one of the game's | Not drawn past the box: the picture says so |
| A dialog of ours | In the middle, with the screen under it. The margins are empty |

### What a menu does not share with a package's HUD

| | One of the game's | One of ours |
|---|---|---|
| Copy, delete | Yes, with Undo. Delete puts a text or picture off the screen | Parts and icons can be copied and removed. Delete also removes a settings caption. Code owns the fixed pieces |
| Add | A copy of one it has | No |
| Order | No: a piece's own depth in the tag is its order. It is a field on the [Tag screen](tags.md) | No |

## Measure

**Measure** in the bar, or M. It is on by itself while a piece is dragged and
while Option is held (`app/menus/measure.rs`, `ui/kit/flat/measure.rs`).

| Drawn | Is |
|---|---|
| Rulers | Pixels from the left and the top of the 4:3 picture |
| Named lines | What the screens are laid out by: the page, the column and the list of `design.yaml` for a menu, the middles of the frame for a HUD |
| The box in the box | What the piece picked really draws, so the room between is its padding |
| Numbers | How far it is on each side from the nearest piece that stands beside it there, else from its panel, else from the screen |

Properties has the left, top, right and bottom margin, to the panel or to a 4:3
screen, and the width and height, as numbers that drag. A margin moves the piece.
A size that can't change says why.

## Faults in red

What the checks find with a place is marked on the picture as it is worked on, with
by how many pixels: words cut off, a letter no font has, a piece past an edge, two
that meet. The findings are the kit's for a menu (`ui_kit::findings`,
[ui-views.md](../../../extensions/game/ui-views.md)) and `hud_edit::checks` for a HUD.

| | |
|---|---|
| A press on a mark | Picks the piece and offers what puts it right: moved, made smaller, over more lines, or other words. Each was tried before it is offered |
| In **Checks** | The first of those is the row's link |
| In **Properties** | The first available mend for the selected piece sits below its field. **Shorten the words** starts typing. Hatching shows the part outside the box |
| What the game shipped with | A note and no mark. A disc menu compares the same sample and language with the unedited disc, including how far words run over and which letters are missing. The HUD keeps its word warnings |

The other languages, split screens and window sizes are looked at one a frame
while nothing is dragged (`app/menus/elsewhere.rs`). One with a fault the picture
does not show has a warning and a count in its picker, and a row in **Checks**:
**Show it there** goes to that size or language with the piece picked. An edit has
them looked at again.

## Layers

| | |
|---|---|
| **Kinds**, **Layers** over Pieces | Kinds groups menu artwork, text and values. Expand repeated row art to pick one copy. Layers lists the front piece first with how many pieces it covers |
| **Layers apart**, L | Draws the layers apart from each other, the lowest at the left foot. A piece is on the first layer above everything it lies over, by what it really draws |

A piece is picked there and moved in the picture. What the one picked covers, and
what covers it, is lit. Twelve layers are the most: the pieces above share the last.
In a package's HUD a piece under another has that one's pixels.

## Moments

**Animation** has a 204-point default drawer and a track for each piece
over the moment picked (`app/menus/moments.rs`). Its bar gives the time
in milliseconds. The status bar
shows game ticks for opening and closing animations. Space plays the moment
and **At rest** restores the picture.

| Of | Moments | Timing |
|---|---|---|
| One of the game's menus | Open, Close, Picked, Pressed, Come back, Waiting | The tag's: drag the end of a bar for its length, and pick a key for what shows and where the piece is. Every piece that plays the track moves so |
| A screen of ours | The same | Open and Close count ticks at 30 a second. A lock explains who sets the timing. Only editable game tracks have handles |
| A HUD | Shield down, Low shield, Pick up, Reload, Damage | The game's code has it. They are examples of the values the pieces read |
| A package's HUD | Those its package names | In [State](#state) |

**Again and again** starts it over, **Speed** is 0.25 to 2 times, and a line's **This
one alone** leaves the others at rest.

The disc preview plays even if its map is closed. **Open main menu map**
opens the selected screen in its map for editing. A screen shared by levels
offers **Open a level** instead. Tab to the button and press Return. Opening
the map refreshes edit access even if the picture stays the same.

## Play

**Play the menu**, or P, goes through the menus in the picture as a player does,
with the sounds and the highlight, and no game running (`app/menus/walk.rs`).

| Key | Controller | Does |
|---|---|---|
| Arrows | D-pad, left stick | Moves the highlight |
| Return | A | Presses what is lit |
| Backspace | B | Goes back |
| X, Y | X, Y | Presses them |
| Escape | | Ends it |

Where a press goes is what the [flow](menu-flow.md) knows. When the game's code
decides between several, the bar asks which. A place that is no screen, a link
nobody has read and one that is missing say so. Lists have their samples. The
browser has no controller.

## Now, Before, Game, Difference

| View | Is |
|---|---|
| Now | Studio's draw, with the edits |
| Before | The same draw with none: the map's own HUD, the disc's own menu, our screen as its file has it, or a package's HUD as it was when it was opened |
| Game | What the paired game shows, taken when it is asked for |
| Difference | The two over each other, with how many pixels differ |

A press on Game or Difference that is on already takes another picture. With no
game paired they say so and nothing changes. Pieces are picked on **Now** alone.

## Pieces

The tree at the left, in the order they are drawn, by kind or by [layer](#layers), with a search. A
piece the state hides is dim and says "not drawn", and one that was changed says
"changed". A double click goes to its values.

The pieces of a package's HUD are a list instead, the same one a block of a tag has
([Lists of entries](../component-kit.md#lists-of-entries)): in the order of the file, with
**Add**, **Insert below**, **Copy**, **Paste**, **Duplicate** and **Delete** over it.

```text
 v Pieces  6                       [+][ins][copy][paste][dup][x]
   :: 0  sb.arm                                          Picture
   :: 1  sb.prompt                              Message, changed
   :: 2  sb.text                   Text, waits for its code
```

| In the list | Does |
|---|---|
| Press, with Command, with Shift | Picks one, one more, every one between. One is always picked |
| Drag, or Option and Up or Down | Puts the picked in another place in the order |
| Drag with Option held | Puts copies there |
| **Add**, **Insert** | Asks what the piece is: words, a message, a prompt, a banner, the training box, a navpoint, the game's bar, or a picture like one of the game's, at that one's place |
| **Copy** and **Paste** | Work from one package's HUD to another |

A copy keeps its lines of the file and the comment over them, and gets a number when
its name is taken (`sb.arm-2`). Each of these is one step of Undo. The game draws every
picture before every text, so the order counts among the pictures and among the texts.

The package's code gives a piece its value by its name. Until it does, a new piece is
drawn here and not in the game: its row says "waits for its code", and the checks say so.
They also name a value the code gives to a piece that is not there.

## Kit

What a screen of ours is made of, and what can be put on any of them. A pane beside
the list, over the views of the kit
([ui-views.md](../../../extensions/game/ui-views.md)), its parts
([ui-parts.md](../../../extensions/game/ui-parts.md)) and its icons
([ui-icons.md](../../../extensions/game/ui-icons.md)), each with a search.

```text
 Kit                          Design                   Properties
 [Views|Parts|Icons]          Quick options            Crown on a hill
 [Find an icon     ]          +-------------------+    Size, ink, tint
 Crown on a hill   40 × 40    | Drop in header    |    Source
 ...                          |                   |    Destination
 [dark][panel][focused row]   +-------------------+    Replaces
 [Use it]                     Views
                              [List] [Form] [Cards] ...
```

### Views

Every view is drawn with sample words, and the one the open screen is on is marked.
In Design the horizontal **Views** strip has a 196-point default drawer
and stays open under a menu while Kit shows Parts or Icons. Choosing a picture opens its trial in Kit.
An icon trial appears over the menu in the same clipped canvas. The drag chip
and drop target appear while carrying the icon.
The options under a view are tried on its picture first: options that don't go together
say why there. **Use it on this screen** puts the screen on it with those options. Its
words and its rows stay, and what it placed by hand goes. A screen the view has no room
for is refused with the kit's own reason, and nothing changes.

With no piece picked, **Properties** has the view of the open screen and its options.
A press on the mark of one puts it back to what the view has. Each change is one step of
Undo, in the screen's file. A mend that is an option of the view
([Faults in red](#faults-in-red)) sets it the same way.

### Parts

A part is a few pieces under one name: a label and its value, a heading and its lines.
Each is drawn alone. **Put it on this screen**, a double press, or a drag onto the
picture puts it on a screen of ours, on a free place near the middle or under the
pointer. A screen on no view, or on one that draws all of its page, has no room for one,
and the button says so. A settings dialog on the menu host accepts one **Caption**.
It becomes a movable, resizable text entry in `widgets.caption`. The game's
header and row help keep their own positions. Undo covers adding the caption,
changing its words and rectangle, and deleting it.

In Design a part is one thing. A press picks one of its pieces and lights the rest.

| Done to one of its pieces | Does |
|---|---|
| A drag, the arrows, a margin | Moves the whole part. Its size is the kit's |
| Words typed over it | Change it on this screen alone. A press on the row's mark puts the part's own back |
| Cmd+D, Delete | Puts another beside it, takes it off |

Under a part stand its size, its pieces and the screens that have it. One that no
screen has can be taken out of the kit.

**Make one of this screen** lists the texts and pictures of the open screen, to tick
those that belong together. They are kept as they lie, and the screen keeps its own.
With the name of a part there is, the new one takes its place: the screens that change
are drawn before and after, over the button. The kit's parts are a file with unsaved
edits like a screen's (`content/ui/parts.yaml`): each change is one step of Undo, and
Save writes it with the screens. A package's parts are listed and used, and changed in
the package's own file. In the browser they are kept among the page's files, and
**Export** gives `parts.yaml` with a screen's file.

#### Of a HUD

With a HUD picked, the pane has the parts of a HUD in place of a page's: a counter, a
meter, an icon with its number
([hud-parts.md](../../../tools/hud-kit/hud-parts.md)). Each is drawn alone over the
game's own HUD. **Put it on this HUD**, a double press, or a drag onto the picture puts
it in the file of a package's HUD, over its other pieces.

| Part | Goes |
|---|---|
| One held to a corner | Under the pointer or on a free place, kept in the frame and held to the nearest corner. The other shapes of the screen get the same place, by their size |
| `counter`, `counter-wide` | After the game's own pills in the grenade row |
| `message`, `prompt`, `banner` | Where the game puts its own |

A press on a piece picks the whole part, so a drag, Cmd+D and Delete are done to all of
it. **Pieces** picks one of them. The offsets under **Place** move that one alone; the
checks then say how far it is from its place in the part, and **Put its pieces back**
under **Part** moves them back.

**Make one of this HUD** takes the pieces ticked, a name and what it is. It writes
`content/ui/hud-parts/<name>.hud.yaml` at once, as a HUD's own edits are, and the HUD
keeps its pieces. With the name of a part there is, the HUDs that have it are named over
the button and changed with it. All of that is one step of Undo in the HUD that is open,
and Undo does nothing once something else wrote one of those files. The browser makes
none.

The files of the checkout stand in for the parts ick comes with, and are read again when
they change. One that is not a part is left out, and the pane says why.

### Icons

The list pairs each icon with its name and size. In Design, Properties shows
the selected icon's size, ink, tint, source and destination. Dragging over a
valid destination previews the replacement in green and names the outgoing
picture. The HUD uses the icon's source colours during the drag. The final
material can change its colour and crop. Release checks the destination again.
In a settings dialog, selecting an icon with the pointer or arrow keys
also previews it in the header. **Use it** or Return applies it. Escape
cancels the preview or drag.

By group, or by the words typed with the best match first. Each stands on black, on a
panel and on the row that has the focus, both cut from the kit's own pages. Under it is
what it means, what to use it for and what not, the maps that have its picture, the
heights it is sharp at and how far it can be coloured. One that is nearly the same as
another says which to take.

**Use it**, a double press, or a drag onto the picture puts it where it goes:

| On | It goes |
|---|---|
| A settings dialog of ours | In the header, if it is one of the pictures a header shows. Enable **Fits the header** in Kit’s settings to list those alone |
| A text of a screen of ours | At the end of its words, for a button or a mark of the game's font |
| The page of a screen of ours | As a piece of its own, to move, copy and delete, if a menu of the game has its picture or its font the character |
| A picture of a menu or a HUD of the game that is open | In place of what the piece draws: its bitmap and its image, as one step. The map has to have the bitmap |
| Anything else | Nowhere: the button is off, and the pointer says why |

A HUD names a sequence of its bitmap and not an image, so an icon that is in none of
the sequences can't be put on one.

The menu on a bitmap icon or picture piece offers **Make a new one based on
this...** and **Update this one...**. The chosen icon or HUD image opens in
the [Make page](../asset-makers.md#the-make-page). For a HUD, Studio follows
the sequence for the window's shape to its image. **Update this one...** fits
the preview to that sprite's rectangle and replaces those pixels in the atlas.

## Properties

| Section | Rows |
|---|---|
| View | Of a screen of ours, with no piece picked: the view it is on and its options ([Kit](#kit)) |
| Part, Icon | Of a piece the kit put on the screen: what it is, its name in the file, and the way to it in the Kit ([Parts](#parts)). Of a package's HUD: also which pieces have moved in it, and buttons to put them back and to pick all of it |
| Place | A HUD's: the corner it is held to, and Across and Down in pixels for each of the three shapes. A menu's: Left, Top, Width, Height and [margins](#measure) in pixels. The HUD margins are under **More** |
| Looks | The picture and material, with the picture itself in the tooltip, and the image for the shape shown. **More** holds the images for the other shapes and mirroring |
| Text | A menu’s words in a multiline field. For a HUD, the string, its alignment, the font for each shape and which value it can write |
| Reads | The values the game hands it, by name, with the number each has in the state shown |
| Shows when, Hides when | The conditions that show it and those that hide it. The ones nobody knows the meaning of are folded, by number |

**Held to** changes the corner and leaves the piece where it is: its place is
counted again from the new corner for all three shapes, in one step of Undo.
A press on a row's mark writes what the tag had, and **Put it back** in the
piece's menu does so for the whole piece.

A HUD's and a menu's fields are those of their tags: the tag's document has
the edit, its Undo and its save, as in the [Tag screen](tags.md). A piece of a
screen of ours is written to the screen's file.

## A package's HUD

The fields a package draws over the game's HUD, such as Superbounce's charge or
a game type's score. **Of packages** under HUD in the list has them. Each is a file,
`content/<package>/huds/<name>.hud.yaml`, drawn by the kit's own preview
([hud-kit.md](../../../tools/hud-kit/hud-kit.md)) over a stand-in of the game's
HUD, with the disc's fonts while a disc is open.

| Section | Rows |
|---|---|
| Place | Its corner, Across and Down for each shape of the screen, and the point of the picture put there. A shape it has no place in has **Draw it here** |
| Looks | The piece of the game whose picture and material it draws |
| Text | The widest words it is given, its font and how it lines up |
| Unlike the game's | Why it is not placed as the piece it copies. The checks ask for a reason |

| State | Is |
|---|---|
| Layout | The game whose HUD it is placed round: Halo 1, 2 or 3 |
| Moment | One of the moments the package names, such as a prompt that is up |

An edit is written to the file as it is made, as every source of a package is, so
there is nothing to save. A drag is one step. **Undo** puts back the very text the
file had. A file that something else wrote starts its steps again, so Undo never
takes that change away.

`superbounce-all` is several HUDs drawn together, in full screen. It has no file,
so it can be looked at and not changed.

## State

What the picture is drawn at. Nothing here is saved.

| Row | Is |
|---|---|
| Shield, Health | 0 to 100 % |
| Rounds, Of, Spare | In the weapon, what it holds, carried |
| Heat, Battery | 0 to 100 % |
| Grenades | How many of each, and which is in the hand |
| Sight | It looks through the weapon's sight, which hides some pieces and shows others |
| As the game | On when Studio opens, with a working radar, a full shield and frag grenades selected. Pick a hidden piece in the list. Switch this off to see the alternatives together |
| Conditions | With **As the game**: the four words of the game's state a piece is shown and hidden by. A known one follows the rows above, the others are set by hand |
| What the pieces read | The value of each input the HUD's pieces read. One nobody knows is 1 until it is set by hand; its mark puts it back |
| Drawn with it | The HUDs of a weapon or a vehicle to draw with this one, as the game does. They are looked at and not changed, and the checks find what overlaps |

**From the game** takes the shield and the health of the player in the paired
game, once or, with **Follow**, as they change. Rounds stay manual.
**Hold in game** makes the game's HUD show this state until **Release**. A
change to the state goes to the game while it is held.

A screen of ours has its named states (which row is lit, what is open, what is
off) and the presses of a pad, which go through them as the game does. One of
the game's menus has the samples its lists are filled with.

## Checks

At the foot: every fault and note of what is shown, then those that are elsewhere
([Faults in red](#faults-in-red)). A row under the mouse lights up its pieces, and a
click picks them, one after the other. A package's HUD also has the pieces unlike
the ones they copy with no reason given, and the pieces and the values of the
package's code that do not meet. `check.run` with `hud.kit` draws every moment of
it in every split screen.

## States

| State | Shows |
|---|---|
| It did not open | Why, and **Open its fields** |
| A package's file has a mistake | Why, with its line. It is drawn as soon as the file is right |
| No HUD to show | The pictures of every HUD there is, or how to get one |
| A HUD that draws nothing | That it has no pieces, and **Show the other HUDs** |
| The HUD of another map is shown | Why the tab in front is not drawn, and **Show this HUD** |
| The HUD globals (`hudg`) | "It has no picture of its own" and **Open its fields** |
| No disc | A menu can't be drawn without one: why, and nothing to press |
| No fonts beside the disc | On the picture: texts are drawn as boxes |
| Can't be changed | The picture and the state still work. Every field is off with the reason |
| The menu is another map's | Every field is off and says which map to open |

## Limits

One piece is picked at a time, but in the list of a package's HUD, and a drag in the
picture moves the one whose values show. The HUD uses the game's materials for its
bitmap and text colours. A piece says when Studio can't draw its material.
The [preview](../../../tools/hud-edit/hud-editor.md#not-modelled) leaves out turns,
changes over time, text scaling and radar blips. Rounds and
grenades can't be read from the game, only held in it. A HUD has nothing for a
team: the colours a team gives it are worked out by its material.

## In the browser

**Game > Menus and HUD** opens it ([web-editor.md](../../studio-web/web-editor.md#ui-screens)). It is this page, with these differences:

| Part | There |
|---|---|
| HUDs | Those of the open map and of the packages ick comes with. The other maps' are shown once their map is open, so there is no **Save map as** |
| New HUD tag | A copy of the HUD that is shown, in a package |
| Words of the game's | Edit the selected text in each language. Saving writes to the browser package |
| Every string | Search the open level, compare languages and follow uses in the dock |
| Now, Before | As here. Game and Difference are not there |
| From the game, Follow, Hold in game, Game backdrop | Disabled with the reason. These controls need a paired desktop game. The state fields still work |
| Play | With the keys |
| A package's HUD | Its file is kept in the browser. **Download** in the bar gives it |
| Make | Its menu says that picture sources need the desktop app |
| Parts of a HUD | Those ick comes with. None is made |
| While the disc is read | The same screen can keep its previous pose. A different screen gets a loading message |

## Keyboard

| Key | Does |
|---|---|
| Tab, Shift+Tab | The next piece, the one before |
| Arrows | Moves it by one pixel, with Shift by ten |
| Option and an arrow | Sizes it by one pixel, with Shift by ten |
| Return | Types over its text |
| Escape | Puts a drag back, else picks nothing. One of a package's stays picked |
| Delete, Command D | Takes the piece away, copies it |
| Command C, Command V, Command A | Copies the pieces of a package's HUD, pastes them after the one picked, picks them all |
| Insert, Shift+Insert | Asks for a new piece of a package's HUD after the one picked, or before it |
| Up, Down in the list | Picks the next, with Shift one more, with Option moves the picked |
| S, O | Snap, Outlines |
| M, L | Measure, Layers apart |
| H | Switch between the level render and the chequer |
| 1 to 4 | How many players, in its panes too |
| A, G, I | All sizes, Safe area, String IDs, in its panes too |
| P, Space | Plays the menu, plays the moment |
| B, held | Shows it as it was before |
| F, 0 | Fits the picture, its own size |

## Calls

`menus.set` opens **Every string** in Screens with `query` and an optional
`string` name or ID. `menus.read` returns the current `strings` selection
and its `uses`. Pass a zero-based `use` to `menus.set` to show that use
above the table. The search and draft stay with the selection.

| For | Calls |
|---|---|
| The page | `menus.read`, `menus.set` (view, screen, button, size, language, words, moment, measure, layers, backdrop), `menus.list`. An explicit screen wins over the selection remembered on leaving Design. Use `pane` to show animation, placement, checks or views. For a requested still, read `backdrop_pending` and `backdrop_detail` |
| Words | `menus.texts`, `menus.type` |
| Its large picture, at the size and in the words set | `menus.render` |
| Movement, Play | `menus.motion`, `menus.track`, `menus.press` |
| Faults, here and elsewhere | `menus.checks`, `menus.mend` |
| Distances, layers | `menus.measure`, `menus.layers` |
| The kit | `menus.views`, `menus.parts`, `menus.icons`, `menus.use`, `menus.part`; `kit` of `menus.set` brings the pane in front on one of them. With a HUD picked `menus.parts`, `menus.use` and `menus.part` are of a HUD's parts |
| A HUD | `hud.list`, `hud.read`, `hud.select`, `hud.set`, `hud.move`, `hud.anchor`, `hud.revert`, `hud.state`, `hud.check` |
| A menu, a screen of ours | `ui.pick`, `ui.widgets`, `ui.select`, `ui.move`, `ui.set_rect`, `ui.set_text`, `ui.set_image`, `ui.revert`, `ui.press` |
| A package's HUD | `hud.kit.list`, `hud.kit.read`, `hud.kit.set`, `hud.kit.revert`, `hud.kit.new`, `hud.kit.copy`, `hud.kit.delete`, `hud.kit.move`, `hud.kit.render` |
| The picture of its pieces | `hud.render` and `ui.render`, with `before` for the one without the edits, and `shapes` for every size. `cells` says where each is |
| The game's | `bench.stage`, and `hud.inputs.set` of the game |
