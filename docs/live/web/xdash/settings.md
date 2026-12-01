# The 3D dashboard's Settings screen

Status: Partly built. The level and its list are in the scene; the rows' icons are not built, and the site's `/dash/settings` still draws the 2D list.
Code: `web/src/xdash/settings.ts` (`createSettingsScreen`, `SettingsSelection`, `SETTINGS_LEVEL`, `SETTINGS_TEXT_FIT`, `clockWords`, `sampleSettings`), `web/src/xdash/settingsLayout.ts` (`SETTINGS_SCENE`), `web/src/xdash/settingsParts.ts` (`SETTINGS_PARTS`, looked up by `partGeometry` in `parts.ts`), `filesMasks.ts` (`settings_home_bgpanel`), `filesMaterials.ts` (`createFilesMaterials`, `cull`); `scene.ts` `settings()` and `goTo("settings")`. Tests: `web/test/xdash-settings.test.ts`.
Switch: none (the harness takes `xdash.html?screen=settings`).

The Settings screen is the retail Settings home (the `theSettingsMenu`
level of `x_settings3.xap` and its `Settings3` scene in `settings3.xip`)
with the site's rows. Its level is the retail one: viewpoint
`theSettingsViewpoint` (position (123.3, −0.918, −152.6), field of view
1.287) and a shell of scale 75 at (123.2, 1.041, −190.3)
(`SETTINGS_LEVEL`). Like the Games screen's, its content fades in over two
seconds the first time it shows.

## The scene

`settingsLayout.ts` `SETTINGS_SCENE` is the scene as the file lays it out:
the pod cluster at the left (its glass ball, socket, arms, supports and
wires), the panel with its header, the SETTINGS title and its masked
backing, six slim bars and their words, the meta tab under the pod, the
right and bottom brackets, the scroll arrows and the B and A pods.
`settingsParts.ts` holds its meshes' sizes as parts. The six bars share one
mesh, a plate with the retail outline and UVs. The tubes' radii are their
meshes' ring radii, taken from the vertex normals. The panel backing's
mask, `settings_home_bgpanel`, is in `MASKS` with the Games screen's.

The falloffs here draw one side unless the retail table marks the material
two-sided (`createFilesMaterials(MASKS, { cull: true })`), as retail draws
them; the Games screen draws both sides of every falloff. `Cell_Light`,
the arms' material, has PodParts' colours.

## The list

`SettingsSelection` is the retail list script:

- six bars; a list of five hides bar 6 and a list of four bars 5 and 6
  (`StartSettingsMenu`), and the panel keeps its height;
- up and down wrap from the first row to the last and back;
- left and right page by six, to the first or last row at most;
- the arrows show when rows lie above or below the six shown
  (`UpdateSettingsMenu`).

The lit bar takes GameHilite_01 and the rest the outline texture
(`gameHilite`), and the lit word HilightedType, the rest NavType. The meta
tab shows the selected row's meta (`UpdateRootMeta`); `clockWords` writes a
date and time as the retail clock row's meta does ("12/14/2022 12:19 AM").

A fresh entry starts at the first row, and `enter(now, item)` comes back to
a row, as retail's `bBackToSettings` does.

## The words

The title, rows and meta tab are fitted to the capture node by node
(`SETTINGS_TEXT_FIT`): the cap height times `k`, the width a further
`wide`, the baseline lifted `lift` em. The title is 1.27, 1.18 and 0.41,
the rows 1.10, 1.29 and 0.15, the meta tab 1.10, 1.41 and 0. BACK and
SELECT match the capture as they are; other screens keep the faces as they
are ([type.md](type.md)).

The measurements are in
[notes/2026-11-30-xdash-settings.md](../notes/2026-11-30-xdash-settings.md).

## Rules and limits

- The rows' icons in the pod's ball are not built; the ball is empty.
- The site's `/dash/settings` still draws the 2D list.

## Related

- [xdash.md](../xdash.md): the dashboard's frame and limits.
- [games.md](games.md): the Games screen, whose materials and masks this
  screen shares.
