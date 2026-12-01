# The 3D dashboard's ACCOUNT screen

Status: Built; the site's FRIENDS flies to the level ([friends.md](friends.md)); ACCOUNT's own page doesn't yet.
Code: `web/src/xdash/live.ts` (`createLiveScreen`, `LIVE_MENU`, `LIVE_STATUS`, `LIVE_WORD`, `LIVE_LIST`, `MARK_ICON`, `pocketScale`, `LIVE_STATE_FADE`, `MESSAGE_LINES`, `messageWindow`), `web/src/xdash/liveLayout.ts` (`LIVE_SCENE`), `web/src/xdash/liveParts.ts` (`LIVE_PARTS`, looked up by `partGeometry` in `parts.ts`), `web/src/xdash/liveTextures.ts` (`pocketTop`); `scene.ts` `account()` and `goTo("account")`. Tests: `web/test/xdash-live.test.ts`, `web/test/xdash-live-parts.test.ts`, `web/test/xdash-live-textures.test.ts`.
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

## The list states

ACCOUNT, FRIENDS and MESSAGES are states of the one Live Today level, at
one camera (the owner's decision). `setMenu` fills ACCOUNT's four bars;
`setRows` gives the bars any number of rows, each with a mark:

- **Scrolling.** Four bars show at a time. The highlight and scroll are the
  account List's (`ListSelection` in `accounts.ts`, from
  `x_AccountSelection.xap`): up and down move a bar, and scroll one row on
  the top or bottom bar; they stop at the list's ends and return false, so
  no sound plays. `select` scrolls a row into view as the List's
  preselect. A bar past the rows hides with its word.
- **The arrows.** The List's `as_arrow_up` and `as_arrow_down` meshes and
  turns, XBoxGreen, HilightedType while the highlight is on their bar. Up
  shows while rows lie above, down while more than four remain. They sit
  where the List puts its own: on the top and bottom bars, inside the far
  end. In bar heights (the List's 1.26, Live's 0.412) the List's arrow is
  0.496 across, its right edge 0.652 in from the bar's end, its centre
  0.057 below the top bar's centre and 0.096 above the bottom bar's; at
  Live's bars that is a scale of 0.262 and a right edge at x 100.903, from
  the straight bars' least far end, x 101.172 (`LIVE_LIST`,
  `ARROW_RIGHT`). One column serves both arrows, clear of Highlight_06's
  slanted end.
- **The marks.** A row's mark is the friend panel's own icon for it:
  Icon_01 an invitation, Icon_02 a friend online, Icon_03 a friend
  request (`MARK_ICON`), at the icon's own scale and turn, NavType, and
  HilightedType on the lit bar. The marks share one column (`MARK_X`,
  x 100.429) whose widest icon, Icon_01 at 0.46 across, ends 0.04 left of
  the arrows. Each mark sits at its bar's centre y, taken from the bar's
  meshes.
- **The status lines.** `showStatus(false)` hides the three status lines
  and their icons, on a single friend's or message's state.
- **The state change.** `crossfade(now, change)` runs `change` (rows,
  pocket, message, status lines) so the words it replaces fade out as the
  new ones fade in over `LIVE_STATE_FADE`, 0.25 s, with no flight: the
  account List's own state change (`STATE_FADE`), by eye, as no retail
  scene has these states. A word node keeps its own `fade` uniform; a mark
  takes its own copy of its material for that. The highlight's texture swap
  is at once.
- **The message area's window.** The area holds `MESSAGE_LINES`, 8 lines:
  its height, 8.5 node units, over the Body face's line drop of 1.
  `setMessageWindow(text, {cut})` ends the eighth line in "…" for a longer
  text; `setMessageWindow(text, {top})` shows 8 lines from `top`, for a
  message's own state, which scrolls (`messageWindow`).
- **The page's buttons.** `targets()` gives the shown bars (`bar:0..3`),
  the shown arrows and the pods, for `XdashMenu.tsx`'s buttons; `point(b)`
  moves the highlight to a bar and `scroll(by)` steps a row.
- **The pods' hover.** The pods have no EggGlow shell of their own, as the
  Games screen's do: retail's A press swaps the outer shell's material,
  `S_Lang_select_pod_outer01`'s, from CellEgg/Parts to EggGlow
  (LiveToday.xap:360-361). `hover(which)` makes the same swap on the pod
  the pointer is on (`POD_GLOW`; B's `_outer02` by the same build, as
  retail's B press swaps nothing), with the glow held at `HOVER`, the other
  screens' by-eye strength ([games.md](games.md)). The pods are the same on
  every state, so the hover is too. A click on a pod is the A or B button
  (`XdashMenu.tsx`).

Live Today has no marks or arrows on its bars: the arrows' place is the
List's carried over, and the 0.04 gap between the marks and the arrows is
by eye. The measurements are in
[notes/2026-12-01-live-list.md](../notes/2026-12-01-live-list.md).

## The pocket word

The header band's pocket, where retail draws the XBOX LIVE logo (a
picture, which doesn't ship), holds a word in the heading face in
OrangeNavType (`LIVE_WORD`, `setPocket`): LIVE on ACCOUNT, FRIENDS or
MESSAGES on those states (the owner's decision). The pocket holds seven
letters at the word's scale; a longer word shrinks to seven letters' width
(`pocketScale`), as MESSAGES at full size ends at the pocket's slope. The
band's texture is painted with the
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
