# Editor guide: UI screens, HUD and tags

Status: Built. The walkthroughs follow the controls in Studio.

Sections 7 to 9 of the editor guide: UI Screens, the HUD tool, and tag fields, announcer and voices. The index is [editor-guide.md](editor-guide.md).

## 7. UI Screens

**UI Screens** shows the screens h2recomp adds to the game (the Game
Options page before a campaign level, the Halo 1 options, multiplayer
skulls, the co-op screens, the Xbox Live sign-in and account screens)
the way the game draws them, without starting the game. Use it to see a
screen in each of its states, try its buttons, check its layout, and
move, resize or retype its widgets.

- **Screens** (left): one filter at the top narrows both trees. **Our
  screens** groups our screens into folders by the start of their names
  (`forge.*`, `skulls*`, ...; the design system and the layouts first),
  each screen with its named states (a list's first, middle and last row
  focused; the sign-in prompt's pages, such as `code-wrong` or
  `checking`). Click a state to show it. **Retail screens** lists the
  game's own screens from your disc, in folders by their tag path. Those
  are drawn for comparison only. The arrows fold; a click on a folder or
  on **Our screens** / **Retail screens** shows all of it (see the grid
  below). The panel scrolls as a whole, so neither tree is squeezed on a
  short window.
- **Grid** (centre, after clicking a folder or a root): a preview of every
  screen in it and under it, by folder. Each tile has the screen's name
  and a red count when the layout checks found something (a tick when
  they found nothing; retail screens are not checked). **Size** scales
  the tiles; **All states** shows every state of our screens instead of
  the first. Pictures draw as they scroll into view. Click a tile to open
  that screen; the names above its picture take you back to the grid.
- **Preview** (centre): the screen at the game's 640 by 480. **Fit**
  shows it whole and centred in the room under the toolbar (the tool
  opens in Fit); **100%** draws a picture pixel to a point, and the
  **Zoom** bar any scale from 25% to 300%, its number the scale shown.
  Larger than the room, the picture scrolls under the toolbar and the
  transport, which stay in view.
  - **Guides** start off, leaving the selected widget outlined.
    **Rects** outlines every widget and marks problems in red.
    **Title safe** shows the area a TV always shows in green.
    **Reserved** marks areas to leave clear in amber.
  - Hover a widget to see its name. With a disc open the pictures use
    its art and fonts. Without one they use placeholders ("synthetic")
    and skip checks that need the art.
  - **Playback** has its own row above the picture. Pick **Open** or
    **Close** and press **Play** to watch the transition, or **Loop** to
    repeat it. Drag **Tick** to scrub through time or **Speed** to play
    at 0.25 to 2 times the usual rate. **Onion** outlines the widgets a
    moment before and after the current pose, and **Rest** shows the
    settled screen.
  - **Editing**: click a widget to select it. Drag it to move it, or drag
    one of its eight handles to resize it. It snaps to other widgets'
    edges and centres; hold Shift to place it freely. The arrow keys
    nudge it a unit at a time (Shift: 10). Double-click a text to retype
    it in place: Enter keeps it, Esc cancels. Esc on its own clears the
    selection. **Undo** and **Redo** step back through your edits, and a
    whole drag is one step. Each edit is checked at once. With **Rects**
    on, a widget dragged off the title-safe area turns red.
- **Inspector** (right):
  - **Page**: what the screen shows, and a pad: **Up**, **Down**,
    **Left**, **Right**, **A**, **B**, **X**, **Y**, **Start** and
    **Back**, in equal columns across the inspector (four while the
    widest key fits). Each press steps the screen as the game would, and the
    line under the pad says what it did (`Down: Focus(1)`,
    `A: Submit("120000")`). Press as many as you like; picking the state
    again on the left starts over. The screens change nothing on your
    machine: their settings live in a scratch profile.
  - **Checks**: what the layout checks found (text that doesn't fit, text
    on top of other text or art, art off the screen, low contrast, a
    missing button legend). Hover one to outline its widgets in the
    picture. "every check passes" when there is nothing.
  - **Widget**: the hovered widget's details (its name, rectangle, text
    or art), as the exported JSON has them.
  - **Selected**: the selected widget's rectangle as numbers you can
    type, its text, its font, justification and colour, **Copy JSON**
    (the widget as the agent API gives it), **Revert widget**,
    **Revert screen** and **Save**. Text you type counts as an unsaved
    edit straight away: Enter or clicking away makes it an edit, Esc
    puts the widget's text back, and Save, Undo, closing and picking
    another widget or screen take what the field shows. Our screens save
    into the checkout the editor was started from
    (`content/ui/screens/<name>.yaml`), with **Save** or File > Save;
    outside a checkout Save is off and the edits stay in memory. When a
    file changes on disk the screen reloads it, unless you have unsaved
    edits to it, in which case it says so and **Revert screen** takes the
    file's version. Closing the tab or quitting lists each edited screen
    file with its own **Save**; the tab's title names an edited screen
    when another is shown, and the list on the left marks it. A retail
    screen's edits are changes to your
    `mainmenu` map (open it first), saved with the map. A picture has
    **Generate image...** ([Generating an image](#generating-an-image)).
    Some widgets
    can't be edited here and say why: a row's value comes from its
    setting, rows sit where the list puts them, and a retail screen's
    texts and title belong to the disc's string table and shared header.
  - **Widgets**: every widget of the screen. Hover a row to light its
    widget in the picture; click it to select it.
  - **Export...**: pick a folder. The editor writes the picture
    (`<screen>-<state>.png`), its widgets (`<screen>-<state>.json`) and
    `sheet.png` with every screen in every state. It refuses a folder
    inside a Git checkout, so pictures of your disc's art never end up in
    a repository.

To open the editor straight on a screen: `h2studio --ui-screen
signin-code/code-wrong --ui-press up,right`.

### Generating an image

**Generate image...** makes a new picture for an image of a bitmap: a
menu icon, a screen's art, a HUD widget's picture or any texture. It is
on a selected picture in **Selected** here, on a bitmap widget in the
HUD tool, and as **Generate...** in the Textures tool's PNG panel. Each
opens the **Image editor** page on that image of the map open in
Studio (for a menu, open your `mainmenu` map first).

1. **Image** is the image the picture goes into; the line under it gives
   its size and format. The picture is made to fit both. **New image**
   beside it (or **New image...** on a selected picture here, or **New
   image, generated...** in the Textures tool) first adds an image to
   the bitmap, the size and format of this one, and generates into
   that: for a bitmap that has fewer images than you need, such as
   `mainmenu`'s eleven game-type icons.
2. Write the **Prompt**: what the picture shows ("a radar dish").
3. Pick the **References**: the images whose style the new one should
   match. For a menu icon, tick the other icons of the same bitmap; they
   are listed as **Image N of this bitmap**. **Add PNG...** adds a file.
   The references are your choice: they go to the generator as they are,
   and the editor never picks any for you.
4. **Alpha** is where transparency comes from. **Auto** keeps the
   picture's own, except that a picture with no transparency going into
   a mask-only image takes it from brightness.
5. Press **Generate**. It takes a minute or more; the window counts the
   seconds and the editor stays usable.
6. **Apply (preview in place)** puts the picture into the image. The
   Textures canvas, this tool's picture and a paired game show it where
   it is used. Not right? **Discard** takes it out, or change the prompt
   or the references and press **Regenerate**.
7. **Accept** keeps it: it is an edit of the bitmap like any other and is
   written when you save the map. **Accept and save art to...** also
   copies the picture and a provenance file (the prompt, the
   references and the generator) into a folder you pick, such as one in
   the repository's `art/`.

To edit part of the texture, paint the region on the bitmap preview. Adjust
**Brush diameter** and **Feather** to control the transition. Erase any area you want
to protect, describe the replacement and press **Edit painted area**.

**Undo mask** and **Redo mask** step through brush strokes, erasures and
**Clear mask** on this image. Changing the target image resets the mask
and its history.

Variations use the current image as their starting point. Extend keeps
the subject in the centre and generates a border within the slot. Make
tileable edits the wrap seams. Inspect the result repeated three by three
to see where adjacent copies meet.

Pick a result from the slot's history and compare it with the original
before accepting. Accept uses the same undo step as a texture import.

Codex makes the pictures. Studio spends OpenAI API credit only when you
ask for it by name (`H2_IMAGEGEN=openai`, or `source: "openai"` on a
concept board); a key in your Keychain never switches it on. If Codex is
signed out, Studio refuses and says to sign in: choose
**File > New picture > Codex** and press **Sign in** (it runs
`codex login` and opens your browser). The same section shows whether Codex
is installed, who is signed in, the model it uses and a **Test** button that
makes one tiny picture ([Codex link](../codex-link.md)).

To make a new picture asset, choose **File > New picture...** (or **New picture**
in the command pane). Choose Codex or Claude for vector art. Pick Texture, Icon, Decal or Sprite, say what it shows,
choose a size, press **Make picture**, look at the preview, press **Try again**
with other words or **Keep** to put it in a
package ([New picture](../new-asset.md)). See [Generating images](../agent-api/agent-api-media.md#generating-images)
for the corresponding agent methods.

### Reviewing agent work

| State | Mark | Means |
|---|---|---|
| Pending | clock | the agent's work is ready for your verdict |
| Changes asked | warning | you commented; the agent sends its work again |
| Accepted | tick | kept |
| Discarded | cross | dropped |

The **Review** pane lists what agents left for you: a picture for a
bitmap, a screen, a tag, or a sketch read, each with a title and the
agent's note. It is
the **Review** pane at the foot of every page, beside
**Console** and **Problems**, so it never covers the World or a column.
An item an agent or the Chat opens shows it, and the command pane opens it
as **Review**. Agents add to it
with `review.add` and `image.generate`'s `review`
([Reviews](../agent-api/agent-api-media.md#reviews)).

1. Open **Review**. The menu over the list narrows it to one state;
   the newest item is first.
2. Click an item. Its target opens: a picture's image in the Textures
   tool, a screen in the UI Screens tool, a tag in its editor, a sketch
   read in the World's Plan layer, the marks drawn over your sketch. The
   pane shows the note beside the list.
3. Look at the work. A picture shows what the slot holds on the left and
   the agent's candidate on the right; the candidate is not in the map
   yet. A screen is drawn in the pane as the UI Screens tool draws it.
4. Give the verdict:
   - **Accept** keeps the work. A picture's candidate goes into its slot
     as one undo step and is written when you save the map. A sketch
     read is approved as it is: the agent may generate the block-out from
     it, and any later change to the sketch, its scale or the marks needs
     your approval again. Only you can approve a read.
   - **Discard** drops it. A candidate never reaches its slot. For a
     screen or a tag the agent takes its edits out.
   - **Ask for changes**: write what to change and press **Send**. The item
     becomes **Changes asked** and the agent reads your words.
   - **Make it again** (pictures): edit the words and press it. A new
     candidate is generated from this one and the item is pending again.
5. Save the map to write accepted pictures (**File > Save**).

The list is kept with your project: in the edit target's package, or in
the workspace when no edit target is set. An accepted or discarded item
takes no other verdict.

### Chatting with Studio

The **Chat** is one conversation with an agent that works Studio for you:
your own Claude or Codex account, run by Rush. It uses Studio's own
methods, so it can do anything you can from the menus, except your
verdicts: Accept, Key, Settle, resolving a review, approving or
exporting. Those it puts in **Review** and tells you what to open.

1. Open **View > Chat** (or **Chat** in the command pane). It opens at the
   window's foot.
2. The first time, the Chat shows **Sign in to Claude or Codex in Rush**.
   Press **Sign in to Claude** or **Sign in to Codex** and finish the
   sign-in in the pane; the Chat opens when it is done. Studio keeps no
   key. Without Rush, the card links its install.
3. Type what you want in the conversation's box. The agent says what it
   calls, what Studio refused and why, and which reviews wait for you.
4. **New chat** starts a fresh conversation; **Close chat** closes the
   view. Both leave the old conversation running in Rush.

Things to ask for:

| Type | What happens |
|---|---|
| place 10 halo 3 elites | Finds the tag by your words across every game's tags (`tag.search`) and scatters ten round the point you look at (`view.aim`, `place.scatter`), one undo step |
| change the time to evening | Sets the time of day (`env.set`) on the paired game, or saves it for the map |
| review player spawns | Lists the spawns, runs the spawn and content checks (`playtest.static`, `check.run`), takes a picture of each spawn and answers with the counts and what to fix first |
| make a new multiplayer map, small island, forerunner structure, 2v2 ctf | Works through the repo's Studio skills: says its plan, makes the map, briefs from the visual bible, drafts the plan, generates the block-out and shows it, then stops at your Accept in **Review** |

How it works: [Studio Chat](../studio-chat.md).

## 8. HUD

**HUD** shows a map's HUDs the way the game places them on the screen,
from the map's own art and the disc's fonts, and lets you fix their
layout: move a piece, change where it hangs from, swap its art, and save
the map. Use it when something on a HUD sits in the wrong place, such as
a converted Halo 1 map's shield bar over its health bar or a grenade
count spilling out of its box.

- **HUDs** (left):
  - **Map** (the menu at the top): the source's multiplayer maps and
    campaign levels, your packages and **Halo 1 sandbox variants**,
    then **Shared and menu**. Pick a map to open it in the HUD tool.
    The filter matches source maps by display name and file name.
  - **Filter**: one filter under the menu narrows the HUDs and the widgets.
  - **HUDs** (a folding header): every HUD of that map, grouped by who uses it: players and
    bipeds, weapons, vehicles, the globals, and the converted Halo 1
    HUDs. Hover one to see who names it. Click one to show it. A `*`
    marks a HUD with unsaved edits.
  - **Widgets** (a folding header): the HUD's pieces in the order the game
    draws them, art (a box) then text (a page). Click one to select it.
    The two lists share the panel's one scroll, so a short window scrolls
    the panel instead of squeezing a list.
- **HUD** (centre): the HUD on a 640 by 480 screen.

```text
 [Full|Half|Quarter] [Fit|100%] [Zoom ##.. 75%] (rects)(frame)
 +----------------------------------------------+
 |  the HUD at 640 x 480, widgets outlined;     |
 |  click one, drag it to move it               |
 +----------------------------------------------+
 State  [Shield ####] [Health #####] [Heat #] [Battery ##]
        [Frags 2] [Plasmas 1] [Loaded 8] [Magazine 36]
        [Frag|Plasma] (zoomed) (o) Gate by state flags
        A [.... .... #... .#..]   B [...]   C [...]   D [...]   (with the gate on)
 > Inputs   [input 3 ####] set by hand (x)
```

  - The first row picks **Full**, **Half** or **Quarter** screen (split
    screen; each widget has its own placement for each), **Fit**, **100%**
    and the **Zoom** bar as in UI Screens (Fit keeps the state rows under
    the picture in view), and two icon toggles: **Outline every widget** (blue: this HUD;
    amber: a HUD drawn with it; grey: hidden by its state flags) and
    **Draw the HUD frame**, the frame the game hangs widgets from
    (green): its corners and centre are the anchors.
  - Click a widget to select it (white outline). Drag it to move it: that
    edits its offset for the screen mode shown, and the whole drag is one
    undo step. Hover to see the HUD pixel under the mouse and the widget
    there. The picture is the editor for positions: no number box sets an
    offset.
  - **State**, under the picture, is bars: shield, health, heat and
    battery (0 to 100 percent), frags and plasmas (0 to 9), rounds loaded
    and the magazine (0 to 999); a switch for the grenade type, an icon
    toggle for zoomed. A bar shows its number on hover or while dragged;
    a double-click types one. **Gate by state flags** hides what the game
    would hide in that state (off: every widget is drawn). The game's
    state words are mostly not known yet, so with the gate on each of the
    four words (A to D) is a strip of sixteen bits you click; the grenade
    type and zoom set the bits that are known. **Inputs** lists the values
    the HUD's widgets read as bars (0 to 10); the ones the editor does not
    know are 1 until you set one, and a value set by hand has a clear
    tool.
- **Inspector** (right):
  - **Widget**: the selected widget's fields, in the same field panel as
    the **Tags** tool (section 9): its name, inputs, the words that show
    and hide it, anchor (which corner of the frame, or the centre),
    flags, bitmap and shader (pick from the map's tags), the sequence,
    offset and registration for each screen mode, and its special type;
    a text widget has its string, fonts and offsets instead of art.
    Hover a field for what it means and where that comes from. A text's
    **Justification** sits above the panel under **HUD fields** (the
    panel shows those bytes as a size it cannot change); an anchor is
    five dots on a small frame, flags a strip of bits. Each change is
    an undo step of the HUD tool (typing in one field is one step). The
    header names the widget with a **bitmap** or **text** badge.
  - **Checks**: art that half covers other art, art off the screen or
    outside the frame, and text that spills out of the art it sits on, or
    over other text. Hover one to outline its widgets in red. Art that
    sits wholly inside another piece (a panel over its meter) is a layer,
    not a problem, and is not listed. Under the checks, notes about what
    could not be drawn (a missing sequence, art that did not decode).
  - **Draw with (weapon held, vehicle seat)**: the game draws the
    player's HUD and the weapon's together. Switch on a weapon's or vehicle's
    HUD to draw it with this one (read-only; open it from the list to
    edit it). The checks then also catch the two overlapping.
  - **Placement rules and their proof**: how the editor places
    widgets, each rule marked E (read in the game's code), V (seen on the
    disc or in a frame of the game) or D (assumed, not proven yet). The
    frame's top and right edges and the split-screen frames are D: if a
    widget near those edges looks wrong in the game, that is why.
  - **Save map as...**: writes a new `.map`, the source byte for byte
    except the fields you edited. It never writes over the map it opened.
    Play it with `H2_MAP_DIR=<that folder> h2 play` (section 11); the
    file must have the disc's map name.

What the picture does not show: widgets' animations and flashes, the
shaders' colours (art is drawn in its own colours, text in light blue),
and text other than numbers (a text shows its string ID's name in angle
brackets).

To open the editor straight on a HUD: `h2studio --hud-map lockout --hud
masterchief`; add `--hud-widget <name>` to select a widget by its name.

## 9. Tags: every field of a tag

A tag's tab shows every field the tag has: a weapon's numbers, a
projectile's flags, a vehicle's weapon reference. Open a scenario first
([Opening a level](../frame.md#opening-a-level)), then find the tag.

### Find a tag

The **tag library** is the column at the window's left edge. Cmd+L (Ctrl+L
outside macOS) shows it and puts the keys in its search.

| Pick | To see |
|---|---|
| The level's name | The open level's tags. Tags you changed stand under **Edited** |
| **All tags** | The whole library's tags |
| **Changed** | The tags you or a package changed |

The filter button's menu arranges the list (**By folder**, **By class**, and for
the level **Related** and **Similar**) and keeps only some classes.

Type words from a tag's name or its type to narrow the list. Click a tag
to look at it in a preview tab, which the next click replaces.
Double-click, or edit the tag, to keep its tab. Alt-click opens it on **Tag
data**. Cmd+P finds a tag from anywhere: start with `#` to see only tags.

Right-click a tag of the level for **Find uses**, which keeps the
tags that reach it and outlines its placements in the World.

### The tag's page

```text
 ▣ battle_rifle  weap  (● Package · scope ▾)  3 unsaved     ‹ ›  Ask  Tag actions  Save
 Weapon   Tag data   Bytes   Live   Changes
 [Find a field] | (Changed 3) (Unnamed) | Compare [Off|Saved|Disc]              ⌄ ⌃
 what the field is · how it is stored · range · Disc · Saved
 Item › Predicted resources 23 › 4 battle_rifle_lod › Weight                       ⎘
 Outline        | the fields                               | Preview, Links, History
 path · problems                                      live state · format · size · maps
```

| Part | What it does |
|---|---|
| Head | The tag's name, type and path, the package its saves go to and the maps they reach, and how many changes are unsaved |
| First tab | The type's own view, such as **Weapon**, **Bitmap** or **Wave**. Types without one open on **Tag data** |
| **Tag data** | The fields, described below |
| **Bytes** | The raw bytes, with the selected field lit |
| **Live** | What a running game has of this tag and what it waits for |
| **Changes** | Every change to the tag with its **Disc**, **Saved** and **Draft** values, its state and the package that holds it |
| **Outline** | The tag's sections and lists. Click one to go there. An amber dot marks unsaved changes inside. A narrow page has **Jump to** in its place |
| Path line | Where the selected field is. Click a part to go there, or `⎘` to copy the path |
| Side panel | **Preview**, then **Links** with what the tag **Uses** and what it is **Used by**, then **History** and **Resources**. On a narrow page, **Preview** and **Links** are buttons beside the tabs |

A tag that cannot be edited here says why in a band above the fields. The
scenario's placements read **Edited in Scene.** because the World edits
them. Structure BSPs and lightmaps edit like any other tag; their lists
keep the length they have.

The files several maps share, `shared` and `single_player_shared`, are not
levels. Pick one in **Maps** and its tags open for editing while your
level stays open.

### Field names

A field's label is its name in words. Select a field to read what it is,
its range, and its Disc and Saved values in the line under the toolbar.
Hover for the same with its type and evidence: `E` names the place in the
game that reads it, `V` a check against the disc.

Fields nobody has named are folded at the foot of each section or list
entry (`3 unnamed · 1 reserved · 5 bytes of padding`). Click the line to
open them, or turn on **Unnamed** in the toolbar to open them all. Each is
labelled by its type and place, such as `Value at +0x14`, and **Show as**
picks how it reads: Decimal, Whole number or Hex. See
[Field names](../editor.md#field-names).

### Find a field

Type in **Find a field** (Cmd+F). The results take the outline's column,
and a click takes the fields there.

| Pick | It looks through |
|---|---|
| **Names** | Field names, then their values |
| **Values** | Values only. A search that starts with `=`, such as `=0.5`, does the same |
| **Changed** | The fields that differ from the saved tag. The toolbar's **Changed** is the same switch |
| **Refs** | The tags that fields point at |

**In:** picks the whole tag or the list entry you are looking at. A search
through a very long list stops to ask: **Continue** or **Search all**.
Cmd+G and Shift+Cmd+G step through the results, and Escape brings the
outline back.

### Change a field

- **Numbers**: drag left or right, or double-click and type. Angles show
  in degrees, and a unit stands beside its number.
- **Text** shows a byte counter while you type.
- **Choices** are buttons for up to four names and a dropdown for more.
  **Enter a number...** in the row menu sets a value outside the list. A
  value with no name reads `Unknown (7)`.
- **Switches (flags)** have a checkbox per named bit. Click the count to
  fold or open a long grid. **Unnamed bits** holds the rest.
- **Colours** open their picker when you click the well.
- **Runs of numbers**, such as a position or bounds, have **View as** and
  **Math...** in the row menu.
- **Names (string IDs)**: type to search the map's names and pick one. A
  name the map doesn't have is added only when you choose **New string**.
  The field says how many places use the name. The folder icon lists them,
  and renames or merges names everywhere.
- **References to other tags** show the name and type. Click the name to
  choose a tag, or `↗` to open it. You can also drag a tag from the
  library onto the field. **Clear** and **Import...** are in the row menu.
- **Data** (raw bytes inside a tag) opens its hex when you open the row. A
  curve opens its curve editor.

The `⋯` at the end of a row is the row menu: copy, paste, reset to the
saved value or the disc's, and **Show in Bytes**. Press `?` for every key.

Counts, addresses and sizes are shown but never edited: change a list with
its own buttons. Every change is one undo step, and one drag is one step.

### Lists inside a tag

Each list has a head with its name and count. Click it to open the list.

| Entries | The list shows |
|---|---|
| 1 | The entry's fields |
| 2 to 8 | A tab per entry |
| 9 and up | A table with a filter. **Columns** picks what it shows |

**+ Add** puts a blank entry at the end. The entry's `⋯`, or a right-click
on it, has **Insert before** and **Insert after**, **Duplicate**, **Delete**,
copy, paste, move and **Compare with element**. The head's `⋯` has
**Paste elements**, **Delete all**, **Copy all**, **Open alone** (the entry
as the whole page) and **Show bytes**. Drag a tab or a table row's grip to
reorder. The two chevrons at the right end of the toolbar open and fold
every list.

A full list can't take another entry until **Edit > Allow growing full
blocks** is on. Other things in the map that point at an entry by its
number are not updated when entries move.

### See what changed

Changed fields carry a bar at their left. **Compare** in the toolbar puts
the saved or the disc value beside each field that differs, with an arrow
that puts it back.

The **Changes** tab lists the changes of **This tag** or **All tags**. Each
state has a chip with its count: **Unsaved**, **Saved**, **Skipped** and
**Needs export**. **Checkpoint…** names the draft as it is, to come back to
it in one step. **Copy to…** writes the tag's saved changes to another
package.

With a game connected on the same map and **Edit** on, changes are sent as
you make them and each changed field says where it stands:

| Mark | Means |
|---|---|
| `Sent · Now` | The game has it and reads it every tick or frame |
| `Sent · Next use` | It shows the next time the game uses the field, such as the next shot |
| `Sent · Next spawn` | It shows on objects made from now on |
| `Sent · Not known` | The game has it. When it reads the field is not known, so reload to be sure |
| `Waiting` | **Edit** is off |
| `Waiting for reload` | It shows when the map loads again |
| `Not sent` | The game refused it. Hover for the reason |

Sending does not save. A change that was only sent is gone when the game
closes.

### Save a tag

**Save** (Cmd+S) writes the tag's changes to the package named in the head,
or to **Unsorted** when none is chosen. A band under the head says what was
saved and lists anything the package could not take. A change marked **Needs
export**, such as a new list order the package cannot hold, is written with
the whole map by **File > Export > Export map...**.

If a run of Studio did not end properly, the band offers **Restore** for
the changes it left. Some data is stored once for two tags: an edit there
names the other tag and waits for **Edit both** or **Cancel**.

### Bytes

**Bytes** follows the field you selected, not the mouse. Type over a byte to
change it; Tab goes to the next field. The **Bytes** pane beside it says what
the bytes are and what they read as: type a number there and it is written.
**Compare with** shows the same bytes on the disc, in a kept point or in
another tag, and **Put this back** takes them. **Data and resources** lists
the raw data inside the tag and each resource (pixels, model geometry, sound)
with the file that holds it and its size.

### Export and import a tag

**The whole tag > Take out as a file…** (the `…` at the right of the tag's
bar) writes the tag to a file of its own, a *tag bundle* (`.h2tag`): its
fields, its lists, the tags it points at by name and its names as text. Tick
**The tags it uses** to put the tags it points at in the same file (and the
ones they point at), and **Its pictures, sounds and models** to copy those in
too (the file gets
large). You can export from any map, the shared ones included. Bundles
hold what is on your disc, so keep them out of Git repositories: the
editor won't write one inside a checkout.

**The whole tag > Read over this tag…** replaces the tag of the open map
with a bundle's tag of the same kind; **Import tags...** (with no tag
selected) replaces each tag of the open map that has the same group and
name as one in the bundle. An import is one undo step and is saved with
the map like any other edit. What to know:

- It replaces tags; it can't add a tag the map doesn't have yet.
- A tag it points at must already be in the map (by name), or the import
  stops and says which.
- Lists take the bundle's length. A list longer than the map's needs
  **Edit > Allow growing full blocks**, as when you add to it by hand.
- Raw data inside the tag keeps its length; a bundle with another length
  is refused.
- Pictures and models in the shared maps carry over between maps of the
  same disc. Ones inside the bundle's own map only carry over into that
  map; elsewhere the tag keeps the map's own, and the log says how many.
- Sounds only import into the map they came from.
- If anything is refused, nothing changes.

### Announcer lines

Open the **command pane** (Cmd/Ctrl+K), search for a character or
`announcer` and open the voice document. It has two panes, **Setup** and
**Lines**. The announcer's **Lines** pane makes announcer lines from text.
Type the line, give a clip id (such as `superbounce`) if it is for one,
and press **Say it**. The voice says it, Studio trims the silence, brings
it to the loudness of the retail announcer lines of the open map and plays
it. The window shows the level it reached, how far it is from the retail
lines, and where the file is. The same text and voice give the earlier
file back from the cache without asking the service again.

The voice is Fish Audio's, and its key is in your Keychain. The first
time, the window shows the command to add it:

```
security add-generic-password -s fish-audio -a "$USER" -w '<your-fish-audio-key>'
```

Studio caches spoken lines under `<data>/announcer/`. Give the line a
clip id and use the document header's **Save** to make it a sound item of
the edit target. [announcer.md](../announcer.md) describes the API export
for bundled art.

### Lines in a game character's voice

Find the character in the **command pane** and open the voice. A voice with no dataset opens
on **Setup**, one that can say lines on **Lines**. **Lines** goes top to
bottom: **Lines** (type or paste many lines, one per line, or import a
text file; each row has an output name and the game sound it replaces),
**Say** (**Say all** says every row of this voice in turn; each row shows
queued, running, done or why it failed, plays, and re-runs on its own),
and **Save** in the header writes the voice's done lines to the edit
target. Buttons that are off say why.

A line for one sound is also made from the sound itself. A dialogue
sound's editor ends with a **Lines** pane: **New line** starts a line this
character never said. Pick the voice (each is listed as not trained,
training or ready; a voice that is not set up has a one-time **Train <name>'s voice**
that runs on this Mac: its four steps, live progress and **Cancel**, ending
on **Voice ready** with a first line to play), type the line or press
**Write with Chat** with a scene and pick one of the Chat's variants, then
**Generate**: three takes, each with its waveform, to **Play**. **Keep**
makes the take a `sound` item of the edit target, with its subtitle.

The first time, open the voice's **Setup**: the model picker, then **Build dataset** reads that
character's lines from your disc, cuts them into clean clips and pairs each
with its subtitle; the lines with no subtitle are transcribed on your Mac.
Studio also installs the voice model (a few GB, once); the window shows the
progress. A line is said in the character's voice, copying the delivery of
one of their own lines (name one under **Reference line**, or leave it to
Studio), and brought to the loudness of their lines on the disc.
**Fine-tune** trains the clone on the whole dataset for a closer voice; it
needs about ten minutes of their speech and takes a while.

**Inventory**, under Setup, shows what your disc and your imported Halo 1
and Halo 3 levels hold for voices before you build anything: per game, the
minutes of usable speech, how many lines have a subtitle, a transcript or
are still waiting, and the share of speech with a subtitle. **Read
sources** reads every map once (it changes no file); hover a game for its
matches and the lines it could not pair.

Everything stays on your Mac: the clips, the transcripts, the model and
the lines are under `<data>/voices/` and Studio's caches, and nothing is
uploaded. A line with a clip id can be copied into a checkout like an
announcer line. [voice-cloning.md](../voice-cloning.md) has the details.
