# The 3D dashboard's Audio CD player

Status: Built. The level and its view; what fills the view from an install is the room's.
Code: `web/src/xdash/cdPlayer.ts` (`createCdPlayerScreen`, `CdView`, `INERT`), `web/src/xdash/cdPlayerLayout.ts` (`CD_PLAYER_SCENE`, `CD_PLAYER_LEVEL`, `knobX`, `trackLineZ`, `CD_MASKS`), `web/src/xdash/cdPlayerParts.ts` (`CD_PLAYER_PARTS`, looked up by `partGeometry` in `parts.ts`); `scene.ts` `cd()` and `goTo("cd")`. Tests: `web/test/xdash-cd-player.test.ts`.
Switch: none (the harness takes `xdash.html?screen=cd&p=0..1&lit=0..3&cover=0`).

Retail's Audio CD player is the level the dashboard flies to when an audio
disc goes in (`default.xap:365-450`, AutoLaunch). The site's room shows it
on the TV while Halo 2 installs: the disc's title over the list, the
install's steps as its tracks, the install's progress on its time slider,
and Halo 2's cover in the visualizer. The rule: the layout is retail's
play-mode scene, measured, and the words are the install's.
The room's TV flies to it from whatever level it shows and back
(`web/src/halo2/dashboard.ts`, [web-room-install.md](../../../apps/h2-web/web-room-install.md)),
with retail's message overlay over it for a failure.

## How it works

| Part | Construction | Kind |
|---|---|---|
| Camera | musicPlayerViewpoint: position (-45.23, 54.81, -202.4), fov 1.316 (`music2.xap:1136-1142`, `CD_PLAYER_LEVEL.viewpoint`) | data |
| Shell | scale 4.3176 at (-47.22, 55, -204.3), swaying with theMusicMenuWaver (`music2.xap:1820-1828`); the cell tiling is the Games screen's | data; by eye for the tiling |
| Scene | `music_playedit2.xip`'s scene with `StartMusicPlayer`'s moves (`music2.xap:1257-1268`): the B and A pods, the menu arm turned away, the audio panel; the transport in Play (`UpdateTransportIndicators`); the nodes off the picture and the ones play mode hides left out (`CD_PLAYER_SCENE`, each node with its line in `default.xap`) | data |
| Parts | each mesh fitted to a plate, lathe, shell, tube or quad (`CD_PLAYER_PARTS`); the meshes identical to measured ones reuse those parts (the crescent, podSupport, armPin, pin, OrbCell, the files screen's pods) | data |
| Materials | the retail table's (`materials_retail.inl`): GameEgg and Cell_Light falloffs, NavType, Material #133 and GameHilite33 solids (`filesMaterials.ts`) | data |
| Backings | plate2b.xbx's mask on the panel backing and Line01 (`CD_MASKS`) | data |
| Track lines | PanelBacking_04 everywhere on the list but tracklist_lines.xbx's eight clear rows, carried into the list mesh's z (`TRACK_LINES`, `trackLineZ`, `linesMaterial`) | data |
| Rows | nine at once (`nPlayVisible`, `VISIBLE_ROWS`); the words and the time of the lit row in CellEgg/Partsz, the rest in Material #1335 (`UpdateTrackList`, `music2.xap:1031-1040`, `ROW_MATERIAL`) | data |
| Knob | x = -1.579 + 0.730 p in the panel's space, p clamped to 0..1 (`SetMusicPlayPos`, `knobX`) | data |
| Transport row | every button FlatSurfaces under a NavType icon or word, none selected (`UpdatePlayerMenu`, `music2.xap:741-768`) | data |
| Greyed | the transport row and the A pod with SELECT at 0.35 of their alpha (`INERT`) | by eye |
| Cover | the visualizer quad (MU_L3_text_tracklist01, inside the orb's glass) shows a picture under the icons' round mask (`cover`) | by eye for the mask |

The words are Text nodes kept by their retail DEF names: TitleText in the
Heading face, squeezed to 15 units; TrackCountText, MusicTimeText and the
rows in the data face, a row's words cut at 12 units and its time at 3.

## Interfaces

`scene.cd()` makes the level on first use; `goTo("cd")` flies to it from
any screen.

- `set(view)`: `CdView` is `title`, `count`, `rows` (up to nine of
  `{ words, time }`), `lit` (the cursor's row, -1 for none), `p` (the knob,
  0..1) and `time` (the time box's words).
- `cover(texture | null)`: the picture in the orb; without one, the dark
  disc.
- `act(input, now)`: B flashes the B pod and returns `{ kind: "back" }`;
  everything else returns `{ kind: "none" }`.
- `targets()`: the B pod only, so the page lays no button over A.
- `hover(which)`: the B pod's glow under the pointer.

## The launch

When the game launches the room's TV leaves the CD player for the
launcher, `goTo("launch")`: retail's theLauncherLevel
(`default.xap:3311-3359`), the level a disc's title launches from. Retail
binds the Xbox logo's background there and sleeps 1.1 s before
`LaunchDisc`; the logo is not in our set, so the launcher here is an empty
level seen from the CD player's viewpoint, and the level change is the
0.75 s crossfade to the clear colour, black. It has no pods and takes no
input. Test: `web/test/xdash-launch.test.ts`.

## Rules and limits

- Numbers only: no retail mesh, texture or font ships; the parts are
  fitted shapes and the masks are polygons.
- Play mode only. The edit and copy modes, the CD stack and the More
  arrows are not in the scene.
- The level draws what it is given. A forward-only knob and the steps'
  words are the caller's.

## Evidence

The method and the fits are in
[2026-11-30-cd-player-measurements.md](../notes/2026-11-30-cd-player-measurements.md),
with the comparison against the owner's capture.

## Not verified

- Why the panel's top edge lies 3% of the picture's height under the
  capture's while its bottom, the pods and the buttons lie on it (the
  scene rasterised from the raw meshes shows the same).
- The wall's brightness against the capture: ours is the brighter.

## Related

- [engine.md](engine.md): the camera, wall, materials, parts and levels.
- [games.md](games.md): the Games screen, whose masks and pods this reuses.
