# Build your first Forge variant on Ascension

Status: Built. This guide covers local multiplayer.
Code: `crates/extensions/game-forge/src/forge_controls/bindings.rs` and `crates/extensions/game-forge/src/forge_screens/menu.rs`.
Switch: [Forge](../../runtime/switches.md).

| Start | Build | Test | Keep |
|---|---|---|---|
| Choose Forge and Ascension | Place a boulder | Switch to player mode | Save a map variant |

## Start a local session

| Where | What to choose |
|---|---|
| Main menu → Settings → Forge Body | **Monitor**, **Sentinel** or **Prophet in chair** |
| Split Screen lobby | As party leader, press **X** on the controller or **E** on the keyboard. Choose **Forge** under **Game Mode**. |
| Game Setup | Choose **Change Map → Ascension** and **Map Variant → Original**. You can also change **Forge Body** here. |
| Lobby | Choose **Start Game**. |

Your profile remembers the body you confirm. If the map lacks that body,
choose an available one for this session. A local map with no body kit
uses the free camera.

## Find an object

![The Objects panel opens on the right with Scenery highlighted.](../../images/forge/objects.png)

Fly above the starting platform with **RB** or **E**. To match the pictures,
click the right stick or press **H** to open **Overlays** and set **Markers**
to **Off**. Close the panel with **B** or **Esc**.

Aim at open space and press **X** or **F** to open **Objects**. If you see **Edit** and
**Duplicate**, back out and move the crosshair off the object.

![The Scenery list with Boulder (granite, small) selected and the remaining capacity below.](../../images/forge/scenery.png)

Choose **Scenery → Boulder (granite, small)**. Use **A** or **Enter** to
confirm a row, or click it. The list closes and a preview follows the
crosshair.

## Place the boulder

![The tool strip names the placed boulder and shows the object count and Unsaved indicator.](../../images/forge/placed.png)

| Action | Controller | Keyboard and mouse |
|---|---|---|
| Move the preview | Left stick | W A S D |
| Push it away or pull it closer | Hold RT and move the left stick forward or back | Scroll |
| Rotate | Hold RT and move the right stick | Hold the right mouse button and move the mouse |
| Place, grab or drop | A | Left click |
| Cancel a preview or hold | B | Esc |
| Undo, redo | Tap D-pad Left to undo, hold it to redo | Z, Shift+Z |

Look down toward a clear patch of ground. Push the preview a little
farther away, then lower it with **LB** or **Q** until the base meets the
ground. Place it. The count goes up by one and **Unsaved** appears.

Undo to remove the boulder and redo to put it back.

## Set a precise angle

![The saved 15-degree step still reads Current while the cursor is on 45 degrees.](../../images/forge/rotation.png)

Open **Tool settings** with **D-pad Down** or **G**, then choose
**Rotation snap**. Move to **45 degrees**. **Current** stays beside
the saved step until you confirm.

Return to the map with **B** or **Esc**. Grab the boulder to turn it
in 45-degree steps, then drop it.

## Adjust the height

![The boulder's action menu with Edit, Duplicate, Delete and Properties.](../../images/forge/actions.png)

Aim at the boulder and press **X** or **F**. Choose **Edit** for
position and rotation. **Properties** opens the settings specific
to that kind of object.

![The coordinate editor highlights Z, the boulder's height.](../../images/forge/coordinates.png)

Select **Z**. Press left or right to nudge the boulder, or confirm the
row to enter a number. Use **B** or **Esc** to return to the map.
The coordinate changes count as one edit when the panel closes.

## Test and save

![The Map variants tab in the Forge menu, with Save highlighted.](../../images/forge/variants.png)

1. Press **D-pad Up** or **Tab** to test the placement as a player.
   Press it again to return to editing.
2. Press the controller's **Back** button or **M**. Use left or right
   to reach **Map variants**.
3. Choose **Save** and enter a name of up to 16 characters. To keep an
   existing version, choose **Save as** and give the copy a different name.
4. To reopen the build, select **Ascension** in **Game Setup**, then
   choose the saved name under **Map Variant**.

See [Forge editing](forge-editing.md#controls) for all controls and
[map variants](forge-map-variants-ui.md) for loading and managing copies.
The [capture script](../../../scripts/agentdrive/forge.go) (`scripts/agent-drive forge-screenshots`) drives this
example in a fresh session and stops short of saving a file.
