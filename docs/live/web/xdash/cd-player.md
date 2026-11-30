# The 3D dashboard's Audio CD player

Status: Partly built. The measured layout and parts; the level that draws them is not built yet.
Code: `web/src/xdash/cdPlayerLayout.ts` (`CD_PLAYER_SCENE`, `CD_PLAYER_LEVEL`, `knobX`, `trackLineZ`, `CD_MASKS`), `web/src/xdash/cdPlayerParts.ts` (`CD_PLAYER_PARTS`, looked up by `partGeometry` in `parts.ts`). Tests: `web/test/xdash-cd-player.test.ts`.
Switch: none.

Retail's Audio CD player is the level the dashboard flies to when an audio
disc goes in (`default.xap:365-450`, AutoLaunch). The site's room shows it
on the TV while Halo 2 installs: the disc's title over the list, the
install's steps as its tracks, the install's progress on its time slider,
and Halo 2's cover in the visualizer. The rule: the layout is retail's
play-mode scene, measured, and the words are the install's.

## How it works

| Part | Construction | Kind |
|---|---|---|
| Camera | musicPlayerViewpoint: position (-45.23, 54.81, -202.4), fov 1.316 (`music2.xap:1136-1142`, `CD_PLAYER_LEVEL.viewpoint`) | data |
| Shell | scale 4.3176 at (-47.22, 55, -204.3), swaying with theMusicMenuWaver (`music2.xap:1820-1828`); the cell tiling is the Games screen's | data; by eye for the tiling |
| Scene | `music_playedit2.xip`'s scene with `StartMusicPlayer`'s moves (`music2.xap:1257-1268`): the B and A pods, the menu arm turned away, the audio panel; the transport in Play (`UpdateTransportIndicators`); the nodes off the picture and the ones play mode hides left out (`CD_PLAYER_SCENE`, each node with its line in `default.xap`) | data |
| Parts | each mesh fitted to a plate, lathe, shell, tube or quad (`CD_PLAYER_PARTS`); the meshes identical to measured ones reuse those parts (the crescent, podSupport, armPin, pin, OrbCell, the files screen's pods) | data |
| Backings | plate2b.xbx's mask on the panel backing and Line01 (`CD_MASKS`) | data |
| Track lines | tracklist_lines.xbx's eight clear rows, carried into the track list mesh's z (`TRACK_LINES`, `trackLineZ`) | data |
| Rows | nine at once (`nPlayVisible`, `VISIBLE_ROWS`); the cursor's row in CellEgg/Partsz, the rest in Material #1335 (`UpdateTrackList`, `ROW_MATERIAL`) | data |
| Knob | x = -1.579 + 0.730 p in the panel's space, p clamped to 0..1 (`SetMusicPlayPos`, `knobX`) | data |

The texts the script fills keep their retail DEF names: TitleText,
TrackCountText, MusicTimeText, TrackName1-9 and TrackNum1-9.

## Rules and limits

- Numbers only: no retail mesh, texture or font ships; the parts are
  fitted shapes and the masks are polygons.
- Play mode only. The edit and copy modes, the CD stack and the More
  arrows are not in the scene.

## Evidence

The scene rasterised through the level's camera lies on the owner's
capture to within a few pixels; the method and the fits are in
[2026-11-30-cd-player-measurements.md](../notes/2026-11-30-cd-player-measurements.md).

## Not verified

- The scene drawn by the engine, against the capture.

## Related

- [engine.md](engine.md): the camera, wall, materials, parts and levels.
- [games.md](games.md): the Games screen, whose masks and pods this reuses.
