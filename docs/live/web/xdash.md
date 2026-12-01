# The 3D dashboard

Status: Partly built. The main menu, the Games screen, the account List behind it with its sign-in-with-a-code field list, and the site's sounds are built; create account and Settings are not.
Code: `web/src/xdash/scene.ts` (`createXdash`). Tests: `web/test/xdash.test.ts`. Dev page: `web/xdash.html`.
Switch: none.

A replica of the original Xbox dashboard's main menu, drawn by three.js on
the GPU: the cell wall round the camera, the orb, the pods and bars of the
four items, their words and the A/SELECT pod, moving as the retail script
moves them. Every mesh, shader and glyph is this project's own; what comes
from the original is numbers, from its scene and script and from Theseus's
documentation of its engine ([THIRD_PARTIES.md](../../../THIRD_PARTIES.md)).
The rule that must hold: no file of the original ships, and a number that
was set by eye to match a capture says so where it is set.

| Page | Covers | Code |
|---|---|---|
| [engine.md](xdash/engine.md) | the camera, the wall, materials, GameHilite, the parts, levels | `scene.ts`, `wall.ts`, `materials.ts`, `parts.ts`, `level.ts` |
| [type.md](xdash/type.md) | the heading, body and data faces, Body Text layout | `text.ts`, `kit.ts` |
| [main-menu.md](xdash/main-menu.md) | the orb, the layout, the selection and the attract | `menu.ts`, `layout.ts`, `ball.ts` |
| [games.md](xdash/games.md) | the Games screen: grid, selection, files materials, masks | `games.ts`, `files*.ts` |
| [accounts.md](xdash/accounts.md) | the account List: SIGN IN's kept accounts and ways in, its selection and pod icon; the field list, sign in with a code | `accounts.ts`, `accountsParts.ts`, `podParts.ts`, `fields.ts`, `fieldsLayout.ts`, `slab.ts` |
| [code.md](xdash/code.md) | the code level: CREATE ACCOUNT? and the create path | `code.ts`, `confirm.ts`, `confirmLayout.ts`, `createOrb.ts` |
| [account.md](xdash/account.md) | the ACCOUNT screen: retail's Live Today level, its ACCOUNT and SIGNED IN states (`/dash/account`) | `live.ts`, `liveLayout.ts`, `liveParts.ts`, `liveTextures.ts` |
| [friends.md](xdash/friends.md) | the FRIENDS and MESSAGES screens: their rows, states, actions and status lines on the Live Today level | `friendsModel.ts`, `dash/liveFlow.ts`, `live.ts` |
| [settings.md](xdash/settings.md) | the Settings screen: retail's Settings home with the site's rows | `settings.ts`, `settingsLayout.ts`, `settingsParts.ts` |
| [cd-player.md](xdash/cd-player.md) | the Audio CD player: the install on the room's TV | `cdPlayerLayout.ts`, `cdPlayerParts.ts` |
| [overlays.md](xdash/overlays.md) | the layer, the keyboard, the message, the wait cursor | `layer.ts`, `keyboard.ts`, `message.ts`, `wait.ts` |

## How it works

`createXdashScene` builds the scene and the camera
([engine.md](xdash/engine.md), "The camera"). `createXdash` draws them
each frame straight to a canvas of its own, and the room's TV draws them
into its own target.

The site's page (`src/dash/XdashMenu.tsx`) and the room's TV
(`web/src/halo2/dashboard.ts`) both run the scene on the page's clock,
`performance.now()` in seconds, so the sway, drift and pulses agree as one
hands over to the other through the TV's glass. The TV changes the
camera's field and aspect as the room's camera goes into or out of its
glass (`tvLens`, [web-room-tv.md](../../apps/h2-web/web-room-tv.md), "The aspect's morph").

Nothing writes depth, as in the original, where every shape draws with
z-writes off and SRCALPHA/INVSRCALPHA blending: the draw order is the order
of the scene file, the wall first (`renderOrder` 0 and 1), then the menu's
shapes as `menu.ts` walks the layout.

### The frame

`createXdash` draws straight to its canvas: an 8-bit, multisampled context
with no depth or stencil buffer, as nothing writes depth. Against the
captures the colours land as the shaders write them, so there is no
display pass.

The pixel ratio starts at the device's, at most 2 (`RATIO`). It steps down by 0.25, to no lower than 1, when over a quarter of 60 frames
take longer than 18 ms. That covers a big screen or a slow GPU. It doesn't
step back up in the same session.

### Into and out of the TV

The room's TV shows this replica, and the site's page takes over from it
through the glass ([web-room-tv.md](../../apps/h2-web/web-room-tv.md),
"The aspect's morph"). A new context and its shaders take most of a
second, which would freeze the picture at the handover, so the room makes
the site's replica ahead (`web/src/dash/xdashReady.ts`): `prepareXdash`, in
idle time once the room is ready, on a canvas of its own not yet in the
page, then `warm()`.
`XdashMenu.tsx` takes it (`takeXdash`) in place of making one, puts its
canvas in the page and draws the first frame at once, not on the next
animation frame, since the view transition holds animation frames until
it is drawn (`dashShown`). Coming from the TV (`fromTv`), the menu starts
as the TV left it, turned to the item with no attract; for GAMES it flies
on to the Games screen `FLY_AFTER` (0.35) seconds after the picture has
taken over, and any other item but escape the page opens as its own A
does, `OPEN_AFTER` (0.35) seconds after (`takeOpening`, `Dashboard.tsx`).

The TV's replica has the site's words as well as its own (`setItems`'s
`others`, `blendWords`), so the escape item's PLAY MORE crossfades into
the site's LIFE'S SHORT on the way into the glass
([web-room-tv.md](../../apps/h2-web/web-room-tv.md), "The aspect's morph"). A replica the room made and nobody takes is let go 5 s after
the room goes (`releaseXdash`).

## Interfaces

`createXdash(canvas)` returns:

- `render(seconds)`: draws a frame at the clock;
- `resize(w, h)`;
- `move(±1)`: up or down the menu; false at either end or during the
  attract;
- `bars()` and `orb()`: where the items' bars and the orb land on the
  picture, as boxes from 0 to 1, for the page to lay its own pieces over;
- `setNotice(server, motd)`: the server's line and the message of the day
  on the main menu ([main-menu.md](xdash/main-menu.md#the-servers-line));
- `press()`: the A button;
- `attract()`: the fly-in;
- `goTo(screen, row?)` and `onArrive`: the move between the main menu,
  the Games screen, the account List, the code level, the ACCOUNT
  screen, the Settings screen, the Audio CD
  player and the launcher (`launch`, black: [cd-player.md](xdash/cd-player.md),
  "The launch") (`row` the List row the highlight starts on);
- `games()`: the Games screen (`setModel`, `picture`, `act`, `point`,
  `targets`);
- `accounts()`: the account List (`setModel`, `enter`, `act`, `point`,
  `scroll`, `picture`, `targets`, `hover`);
- `account()`: the ACCOUNT screen, Live Today (`setMenu`, `select`,
  `setGamertag`, `setDate`, `setMessage`, `setStatus`, `hover`);
- `settings()`: the Settings screen (`setItems`, `act`, `enter`,
  `targets`, `selection`);
- `cd()`: the Audio CD player (`set`, `cover`, `act`, `targets`,
  `hover`);
- `layers`: the overlays (`get("message")`, `get("wait")`, `show(now)`,
  `hide(now)`, `owner`);
- `message`: the message overlay (`tell`, `ask`, `block`, `close`, `act`,
  `point`, `targets`, `selected`, `onChange`);
- `keyboard`: the keyboard overlay (`show`, `close`, `act`, `point`,
  `mirror`, `targets`, `lineBox`, `caretAt`, `onChange`), which
  `web/src/dash/keyboardInput.ts` puts a hidden input behind;
- `canvas`: the canvas it draws to;
- `warm()`: compiles every level's shaders ahead, and, on a canvas not
  yet in the page, draws a frame with them, so their first use costs
  nothing later;
- `dispose()`.

The dev page `web/xdash.html` (not built) takes:

- `?w=&h=` for its size; a picture larger than the window is scaled down
  to fit it, its drawing buffer still `w` × `h`, so it is never cropped;
- `?ref=<file in public/_ref/>&split=` to lay a capture over the left part
  of the frame;
- `?attract=1` to fly the menu in;
- `?art=<url>` to hold a picture in the orb;
- `?screen=account` to open on the ACCOUNT screen with sample words;
- `?screen=settings` to open on the Settings screen, and `&rows=4..6`
  for how many of the sample rows show;
- `?overlay=wait` to show the wait cursor's layer, and W to show or hide
  it;
- `?overlay=keyboard` to show the keyboard over its hidden input: by
  default the scene file's NAME SOUNDTRACK and "My Mix", or `&title=`,
  `&text=`, `&max=` and `&field=username|code|invite`. K shows it. The
  focused input takes typing, paste and IME, Enter for DONE and Escape to
  cancel, and a pad drives the keys; with the input unfocused, the arrows,
  Enter (A), Escape (B), Tab (X), Backspace (LB), Space (RB), Shift (L3),
  `[` and `]` (LT and RT) and End (Start) do;
- `?overlay=message` to show the message: by default f069's BlockUser, or
  `&kind=tell|ask`, `&text=` and `&default=yes|no`. M shows or hides it,
  and `messageDialog.ts` lays its buttons over the canvas;
- `?screen=accounts` to start on the account List, with
  `&accounts=MasterChief,Arbiter` its kept accounts (the first active,
  empty for none) and `&title=`; `&into=accounts` makes A on the main menu
  fly there in place of the Games screen;
- `?screen=cd` to start on the Audio CD player with a sample install:
  `&p=0..1` the knob and the percentage (0.46 by default), `&lit=0..3` the
  lit row, `&cover=0` to leave the orb dark; B goes back to the menu;
- the arrow keys to move, Enter or A to press.

### Sound

`web/src/dash/dashSound.ts`, the site's only: a falling blip for a move, two
notes a fifth apart for A, a falling note for B, a short high note as a
message closes (retail's Completion Beep, by ear), the keyboard's two
keystrokes (`stroke1` a light tick as the highlight moves, `stroke2` a
firmer click as a key is pressed, after Global Keyboard Stroke 1 and 2, by
ear), two low notes for a refused key (`error`, after Global Error Message
B, by ear), a band of noise that
sweeps up and back with a low swell while the camera flies between screens,
and the four Live notifications, retail's only cue for them
(`OnGameInvite`, `OnFriendRequest`, `OnFriendOnline`, `OnFriendOffline` in
`x_default.xip`'s `default.xap`, whose sound files aren't in our set): three
rising notes for a game invitation, two for a friend request, a soft rise
for a friend coming online and the same fall for one going offline, all by
ear ([friends.md](xdash/friends.md#notifications)) (`DASH_SOUND`). All made with Web Audio; no retail sound ships. The room's
mute (`h2r-room-sound`) mutes them, and they start with the visitor's first
key, click or touch. The room's TV has its own (`crtAudio.ts`).

## Rules and limits

- No original file ships: not a mesh, texture, font or sound. Numbers only.
- These values are set by eye against the captures, each commented where it
  is set:
  - the Games screen's wall tile counts;
  - the Games screen's badges: which of Halo 2's menu pictures each kind
    takes, and their ink's alpha gain and lightness range
    ([games.md](xdash/games.md#the-badges));
  - the harness sphere's alpha;
  - the heading's baseline drop, and the hyphen's and the digit 1's
    shapes in the heading face (no capture shows them);
  - the List's Live icon chrome (Metal_Chrome's anisotropic shader is not
    in the data) and its emblem in the icon's place;
  - the field list's 0.25 s crossfade with the List, its slabs' dropped
    side walls and its backing's hard edge;
  - the place and size of the ACCOUNT screen's LIVE word, which stands in
    for the logo, a picture with no Text node, and the smoothing and fade
    of the pocket's top edge behind it; the pocket's seven-letter limit;
  - on the Live level's list states, the gap between the row marks' column
    and the scroll arrows ([account.md](xdash/account.md#the-list-states));
  - the Live level's 0.25 s crossfade between its states, the message
    area's words for a friend or a message, and a message's text scrolling
    past the bars' ends ([friends.md](xdash/friends.md#the-screen)), and
    the four Live notification sounds, by ear;
  - the main menu's server line and message of the day: their place (the
    block's middle at the A pod's, left-aligned, ending 0.03 of the
    picture before the A pod); their face, colour, sizes and line gap are
    Live Today's ([main-menu.md](xdash/main-menu.md#the-servers-line)).
  - ACCOUNT's message area with no message of the day, and SIGNED IN's
    words for a device and its waiting and unreadable bars
    ([account.md](xdash/account.md#account-and-signed-in)).
- `orangeEggGlow` is drawn solid: the 5960 material is textured (`Pulse1`)
  and Theseus doesn't trace the texture.
- The camera's flight eases out where the retail's keeps a constant rate.
- The message has no progress bar (ShowProgress), and panel8's one-texel
  bottom rule is not drawn. Its Body words are in the data face, narrower
  than retail's, so a line holds more before it wraps.
- The keyboard has no Japanese grid and no fade at the end of the edit
  line; the hidden input stands for retail's USB-keyboard path
  (TIDactivate). Its pointer highlight and the typing sounds are by eye.
- The layer's wash lerps in a straight line: Theseus names the lerper but
  not its curve, and the transform lerps are straight.
- The Games screen's game picker (the retail device picker, for more than
  one game), its per-list screens, create account and the Theseus-only
  cell orb are not built. The Settings screen is in the scene, without
  its icons; the site's `/dash/settings` still draws the 2D list. Game variants, map variants and theater films
  have no source yet.

## Evidence

- The retail engine's transform, draw state and projection rules come from
  Theseus's `SceneGroups.md`, and the material colours from its
  `materials_retail.inl` ([THIRD_PARTIES.md](../../../THIRD_PARTIES.md)).
- The selection and the attract come from the retail `default.xap`
  (`Update4ButtonMainMenu`, `MainMenuAttract`, the main menu's `onLoad`).
- The Games screen's layout comes from the retail `x_memory3.xap` and the
  `Memory_Files2` scene, and its grid from Theseus's `SavedGameGrid.md` and
  `savegame_grid.cpp`.
- The Settings screen's layout and list script come from the retail
  `x_settings3.xap` and Theseus's `settings3.xip`.
