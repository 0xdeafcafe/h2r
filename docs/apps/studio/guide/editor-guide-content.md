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
in the command bar). Choose Codex or Claude for vector art. Pick Texture, Icon, Decal or Sprite, say what it shows,
choose a size, press **Make picture**, look at the preview, press **Try again**
with other words or **Keep** to put it in a
package ([New picture](../new-asset.md)). See [Generating images](../agent-api/agent-api-media.md#generating-images)
for the corresponding agent methods.

### Reviewing agent work

| State | Mark | Means |
|---|---|---|
| Pending | eye | the agent's work is ready for your verdict |
| Changes asked | alert | you commented; the agent sends its work again |
| Accepted | tick | kept |
| Discarded | cross | dropped |

The **Review** panel lists what agents left for you: a picture for a
bitmap, a screen, a tag, or a sketch read, each with a title and the
agent's note. It is
the **Review** tab of the drawer under the page in every scope, beside
**Console** and **Problems**, so it never covers the World or a column.
An item an agent or the Chat opens shows it, and Go to anything opens it
as **Review**. Agents add to it
with `review.add` and `image.generate`'s `review`
([Reviews](../agent-api/agent-api-media.md#reviews)).

1. Open **Review**. The buttons over the list narrow it to one state;
   the newest item is first.
2. Click an item. Its target opens: a picture's image in the Textures
   tool, a screen in the UI Screens tool, a tag in its editor, a sketch
   read in the World's Plan layer, the marks drawn over your sketch. The
   panel shows the note beside the list.
3. Look at the work. A picture shows what the slot holds on the left and
   the agent's candidate on the right; the candidate is not in the map
   yet. A screen is drawn in the panel as the UI Screens tool draws it.
4. Give the verdict:
   - **Accept** keeps the work. A picture's candidate goes into its slot
     as one undo step and is written when you save the map. A sketch
     read is approved as it is: the agent may generate the block-out from
     it, and any later change to the sketch, its scale or the marks needs
     your approval again. Only you can approve a read.
   - **Discard** drops it. A candidate never reaches its slot. For a
     screen or a tag the agent takes its edits out.
   - **Comment**: write what to change and press **Comment**. The item
     becomes **Changes asked** and the agent reads your words.
   - **Regenerate** (pictures): edit the prompt and press it. A new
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

1. Open **View > Chat** (or **Chat** in Go to anything). It opens in the
   Console at the bottom.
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

**Tags** shows every tag of the open map. Editable fields include a
weapon's numbers, a projectile's flags and a vehicle's weapon reference.
Open a map in **Maps** first (a disc map, one of your
packages, or a converted Halo 1 map), then select the **Tags** tab beside **Scene**.

- **Which map** (the list at the top left) groups the source's maps by
  type, with caches such as `shared`, `single_player_shared` and
  `mainmenu` at the bottom under **Shared and menu**. Browse another
  map's tags read-only or select the row marked **(open map)** to
  edit the Scenario tool's map. Selecting `shared` or
  `single_player_shared` in **Maps** opens its tags here.
- **The tag tree** (left) starts with **Scenario**. Expand Structure,
  Skies, Objects or Other references to see what the level uses. Select
  Globals to inspect the map's globals tag. Each object palette row gives
  the number of placements using that entry. Selecting it opens the tag
  and outlines its placements in the viewport. **All tags** offers
  **Groups** and **Paths**. Search with words such as `weap rifle`, each
  matching the group or name. **Not reachable from the scenario** helps
  find tags outside the walk from the scenario and globals. If that walk
  is incomplete, the section says so and leaves the list empty.
  A `*` marks an edit. `[Pending]` marks edited tag metadata waiting
  to reach a paired game. Double-click a tag to open it as a tab in the
  bar, in the editor its kind gets (a bitmap in **Textures**, the
  scenario in **Map**, the rest here); each tag's tab has its own undo. Shared-cache marks show where the data lives,
  such as `[shared]` for resources and `[in shared]` for tag fields.
- **The fields** (Inspector) are the selected tag's fields, top to bottom.
  Fields we have a name for show it in white; the rest show grey, named
  by where they are (`+0x14`), with their value shown the way it looks
  most likely (a decimal number, a whole number or hex). Right-click a
  grey field to see it another way. Hover a field for its type, where it
  is and what we know about it.
- **Scenario** shows the source fields read-only. Expand a placement or
  palette block and choose **Open … in Scene**. A placement link selects
  the displayed placement if it exists. A palette link selects the
  first placement that uses the displayed entry.
- **Structure BSPs and lightmaps** open in the field inspector. Their
  rows identify the BSP. Field and block edits save to that BSP's
  region, and blocks use their original capacity.
- The **Bytes** lens of the Bench shows the field you last clicked in the
  fields list; moving the mouse does not change it. **Field details**
  explains the field: what it is, its unit, its value in the map file
  when you changed it, with **Reset to file value**, and when the game
  sees a change. **Developer details** inside it has the path for
  scripts, the offset, the address and the bytes. **Bytes** (open) shows the raw bytes of the field's
  part of the tag, the field lit in blue and bytes you changed in orange.
  **Data and resources** lists each block of raw data inside the tag
  with its size, and each resource (pixels, model geometry, sound) with
  the map it is in (`local` for this one, or `shared`,
  `single_player_shared`, `mainmenu`), where and how big. A bitmap has
  **Preview**, which draws its first image.

### Field names

Hover a tag field to read its description in the tooltip and the detail
row. A field with no established name
is labelled by its type and offset (`Value at +0x14`) and sits in the
folded **Unnamed fields** group at the end of its element, which says
what it holds; **Show unnamed fields** opens every group, and **Show
as** picks how an unnamed value reads (Decimal, Whole number or Hex). The
evidence line, when there is one, identifies an engine reader with `E` or
a disc check with `V`. See [Field names](../editor.md#field-names).

How to change things:

- **Numbers**: drag left or right, or double-click and type. Angles show
  in degrees.
- **Choices**: click the value to open the picker, type to narrow it and
  pick a named value. **Enter a number...** sets a value no name covers;
  such a value reads `Value 7 (not named)`.
- **Switches (flags)**: the row says how many are on (`2 of 9 on: Loud,
  Quiet`). Open it to tick named switches; the rest are under **Unnamed
  bits**, each `Bit 7`.
- **Colours**: click the swatch.
- **Names (string IDs)**: type a name and press Enter. A name the map
  doesn't have yet is added to it when you save (under 128 characters).
  Undo takes it back. Maps with new names have not been tried in the game
  yet.
- **References to other tags**: the row shows the kind and the tag's
  name (hover for its full path). **...** opens the picker: type to
  narrow it and pick a tag, or **No tag**. Only tags of the right kind are
  listed, all of them; when several kinds fit, **Kind** narrows to one.
  **Open** jumps to that tag, **Import...** replaces that tag with a tag
  bundle, and **Clear** sets the reference to no tag.
- **Lists inside a tag (blocks)**: each list is a bar on the page. Click
  the bar to open it: it shows one entry's fields, and the button beside
  the list's name (`1  scope`, the entry's number and its title or name)
  opens the list of entries to pick another; a long list has a filter
  box there. Under the bar, **Add** puts a blank entry at the end,
  **Insert** puts one before the entry shown, **Duplicate** copies it,
  **Delete** removes it and **Delete all** empties the list. **Open
  alone** shows one entry as the whole panel, with breadcrumbs back to
  the tag. The two chevron buttons at the right end of the toolbar open
  and fold every list. **Edit > Allow growing full blocks** lets lists in ordinary
  tag data grow beyond their original size. Save writes the longer list
  at the end of the map's tag data. Hover a greyed-out button for the
  reason. Other things in the map that point at
  a list entry by its number are not updated when entries move.
- **A tag you change joins your project**: the first change to a tag
  from the disc brings it into the project without asking, and its
  Changes tab lists what you changed. Undo every change and it is the disc's
  tag again.
- **Data** (raw bytes inside a tag): edit the hex; the length must stay
  the same.

Some things are shown but cannot be changed, with the reason shown:
counts and addresses (use Add/Remove to change a block) and scenario
fields (use the Scenario tool for placements).

Every change is an undo step (one drag is one step). **Export map...**
writes your tag edits and placement edits together. **Save** on the edit
target holds the tag edits; it names placement edits as not saved and
opens **Export map...** for them. The Scenario tool's
`*` shows when the map has unsaved edits of either kind.

### Export and import a tag

**Tag > Export...** at the right of the scope row writes the selected tag to a file of its
own, a *tag bundle* (`.h2tag`): its fields, its lists, the tags it
points at by name and its names as text. Tick **With referenced tags** to put the
tags it points at in the same file (and the ones they point at), and
**With resource bytes** to copy its pictures and geometry in too (the file gets
large). You can export from any map, the shared ones included. Bundles
hold what is on your disc, so keep them out of Git repositories: the
editor won't write one inside a checkout.

**Import over this tag...** replaces the selected tag of the open map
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

Open the **command bar** (Cmd/Ctrl+K), search for a character or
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

Find the character in the **command bar** and open the voice. A voice with no dataset opens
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
