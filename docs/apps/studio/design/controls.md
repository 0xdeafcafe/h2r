# Cursors and buttons

Status: Built. Window, game and headset checks are outstanding.
Code: `crates/apps/studio/src/ui/screens/controls/`, `crates/apps/studio/src/app/controls/`, `crates/formats/content/src/controls.rs`, `crates/tools/workspace/src/controls.rs`.
Switch: `--icons auto` for device pictures in play. See [button icons](../../../platform/input/button-icons.md).

Open **Tag > Cursors and buttons** in ick, or **Tools > Cursors and
buttons** in the browser. Choose the working package under **Saves to**.
Pick a set, choose **New set** (N), type over the selected name and
press Return. Escape cancels the copy. F2 renames a copy and Delete
removes it. Right-click or Shift+F10 opens the actions for a row or picture.

The built-in sets are read-only. Copies keep the pictures and layout.
Assign a character or device to put the copy into use. Save writes a
single all-maps data item, `ui/controls.json`, with the pictures inside.
The package lock and undo history cover both editors. Enable the package
and relaunch the game after changing the pictures. The game caches each
cursor variant and patches fonts when it opens them.

## Screen

Press 1. Pick **Rest** or **Pressed**. Drop a picture on the canvas or
choose **Replace** (Return). On desktop **Make with AI** starts a draft
without attaching the old picture. Keep returns to the original selection.

Drag the gold target to place the click, or focus the canvas and use the
arrows. **Same for both** links the two hot spots. Size is in menu pixels.
Across and Down count pixels from the top left of the 128 px picture.
A clipping warning gives the edge, direction and value that would fit.
An invalid draft can be corrected before saving. Choose **Used by** to
move the assignment for Spartan, Elite or both. Unassigned characters
use their built-in sets.

Try the pointer on Quick options. Click or press Space to choose a row,
use the arrows to change a value and Escape to leave its choices.
The 352-point square canvas and 472 × 354 menu sit side by side with a
24-point gap. Both pictures scale together as the document narrows.
The small browser build needs `web-screens` for this menu.

## Headset

Press 2. Try the same set in one eye or press B for both. The preview
uses a simulated hand and 64 mm eye spacing. At the reference stage width
of 880 points, the default panel is 768 × 576 points. **Picture** uses the
built-in centred motif or the package's two states. **Dot** uses a white
disc. Size is angular. The laser has a hand, colour and thickness in
millimetres. Panel distance and width are in metres. Scrub or type a
number, or use its change mark or right-click to restore the default.

These settings apply across the package. Motion smoothing, hold times
and stick thresholds stay in [VR tuning](../../../extensions/game/vr-menu-panel.md#tuning).
The [Quest viewer](../../../extensions/game/vr-menu-panel.md) receives
the pictures and beam colour and draws the pointer locally.

## Buttons

Press 3. Pick one of the 18 Xbox controls. Arrows move through the grid.
C switches to **Compare all**. Hover for the code point and picture size.
Drop on a tile in the selected column, press Return to replace it, or
copy that control from another set. **Restore Xbox** clears the tile.
The grid dims the fallback. Prompts draw it at full strength. Open the
disc or maps folder for Xbox glyphs and the game's own lettering.
The normal grid uses 136 × 144 tiles with 48-point picture wells and
76-point prompt previews. The Properties pane heading follows the
selected control.

Choose **Pressed by** (P), release the controls, then press or move one
on the pad. Escape stops listening. This records the device and swaps two
bindings. Sticks swap as pairs of axes. Clicks, triggers and buttons can
swap with one another. The picture stays with the Xbox action. To show
a red B for Select after swapping A and B, put that picture on A.

Right-click the set and choose **Device** to edit or clear its match.
The last enabled set matching the full player-one pad name wins, ignoring
outer spaces and ASCII case. A browser needs a standard gamepad layout
and may report a different name from the desktop driver.

## Checks

The [agent methods and capture sequence](../agent-api/agent-api-methods-assets.md#cursors-and-buttons)
use the same commands as the page. `shell.open {"page":"controls"}`
opens the tab. The frame body is `page:controls`. Its strip entry
reports `dirty`, `can_undo` and `can_redo`.

The Studio tests in `headless/control_screen_shots.rs` exercise the
controls and write each view at 1440 × 900 and 1000 × 700 under
`$TMPDIR/studio-frame-shots`. Compare the set list, selected picture,
menu aim and prompt strip with the approved drawings. For the game and
Quest, use the same data directory as ick. Pass it to `h2 vr --data`
explicitly because VR has its own default directory.
