# The 3D dashboard's ACCOUNT screen

Status: Built as a still level with its words; the site's pages don't fly to it yet.
Code: `web/src/xdash/live.ts` (`createLiveScreen`, `LIVE_MENU`, `LIVE_STATUS`, `LIVE_WORD`), `web/src/xdash/liveLayout.ts` (`LIVE_SCENE`), `web/src/xdash/liveParts.ts` (`LIVE_PARTS`, looked up by `partGeometry` in `parts.ts`), `web/src/xdash/liveTextures.ts` (`pocketTop`); `scene.ts` `account()` and `goTo("account")`. Tests: `web/test/xdash-live.test.ts`, `web/test/xdash-live-parts.test.ts`, `web/test/xdash-live-textures.test.ts`.
Switch: none (the harness takes `xdash.html?screen=account`).

The signed-in ACCOUNT screen is the retail Live Today level
(`LiveToday.xap`'s `theLiveToday` over `livetoday.xip`, the 5960
dashboard's signed-in Xbox Live page) with the account's words in it. Its
level is Live Today's: viewpoint `theLiveTodayViewpoint` (position (102.5,
3.965, −215.8), field of view 0.622) and a shell of scale 12.1811 at
(100.6, 5.085, −223.1), swaying with `theLiveTodayWaver` at 0.75 rpm.

## The scene

`liveLayout.ts` `LIVE_SCENE` is the scene as the file lays it out: the
panel with its tubes, grills, chrome, footer and header band, the B and A
pods, four menu bars (`Highlight_05` to `_08`), the three status icons and
the Text nodes. `liveParts.ts` holds its meshes measured into the part
kinds of `parts.ts` ([engine.md](engine.md), "The parts"), the grills as
ribs and the header band as a sweep. `createLiveScreen` draws it in node
order, as the retail does.

## Materials and textures

The materials are the scene's own from the retail table: the falloffs
(`grill grey`, `grey`, `dark green panels falloff` and the shared ones),
the solids (`dark green panels`, `orangeEggGlow`), and five MK_MODULATE
materials (`button`, `highlight`, `LiveChrome`, `footer`, `live header`),
each drawing its texture's RGB at the shared pulse's alpha, as GameHilite
does (`materials.ts` `modulate`). `liveTextures.ts` paints the five
textures from measured numbers.

`orangeEggGlow` is drawn solid: the 5960 material is textured (`Pulse1`),
and Theseus doesn't trace the texture.

## The menu and the words

The menu pairs its words with its bars as `UpdateLiveTodayMenuHilite`
does (`LIVE_MENU`): `text_menu_01` with `Highlight_06`, `_02` with `_05`,
`_03` with `_07`, `_04` with `_08`. Selection is a texture swap: the lit
bar draws `highlight` and its word `HilightedType`; the rest draw `button`
and `OrangeNavType` (249, 152, 25, alpha 178). The screen fills the
gamertag and date (end-justified), the message area (`message_Text_01`,
wrapped at 10.5) and the three status lines beside their icons
(`LIVE_STATUS`).

## The LIVE word

The header band's pocket, where retail draws the XBOX LIVE logo (a
picture, which doesn't ship), holds the word LIVE in the heading face in
OrangeNavType (`LIVE_WORD`). The band's texture is painted with the
pocket dark, its top edge the fill's curve smoothed (`pocketTop`, a
Gaussian of 24 texels) and fading in over 6 rows: in the retail file the
logo's glow hides that edge. The word's place and size and the edge's
smoothing are by eye (xdash.md, "Rules and limits").

The measurements are in
[notes/2026-11-30-live-today.md](../notes/2026-11-30-live-today.md).

## Related

- [xdash.md](../xdash.md): the dashboard's frame and limits.
- [accounts.md](accounts.md): the account List, SIGN IN, which signing in
  leaves for this screen.
