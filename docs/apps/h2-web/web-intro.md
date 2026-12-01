# The intro movie on the room's TV

Status: Partly built. The movie plays from the visitor's disc on the room's TV; it is unchecked in a browser ("Not verified").
Code: `web/src/halo2/intro.ts` (`playIntro`), `introState.ts` (`INTRO`, `introStep`), `bootFlow.ts` (`introWanted`, `launches`), `Home.tsx` (`startIntro`, `bootIntro`, `send`, `skip`), `room.ts` (`Room.film`), `crtAudio.ts` (`RoomSound.stream`), `pageInput.ts` (`prompt`, `deviceOf`, `firstDevice`); the decoder in `crates/apps/h2-web/src/movie.rs`. Tests: `web/test/halo2/introState.test.ts`, `web/test/halo2/bootFlow.test.ts`, `web/test/halo2/pageInput.test.ts`, `crates/apps/h2-web/src/movie.rs` (`mod tests`).
Switch: none. The module's `movie` feature (on by default) holds the decoder ([web-play.md](web-play.md), "The intro movie").

| The movie | The TV shows | Skip | The game's picture |
|---|---|---|---|
| `waiting`: the game's code is not done | the CD player and its progress | no | waits |
| `racing`: the runtime took the boot, the movie is opened, no frame yet | the launcher's black | no | waits |
| `playing` | the movie, with the loading line under it | once the game's first frame is in | waits for the end or a skip |
| `over`: ended, skipped, or failed part way | the launcher's black | no | arrives once ready |
| `none`: lost the race, no intro, reduced motion, a retry of a disc that broke | the launcher's black once the runtime takes the boot (on a retry, the CD player until the game's picture) | no | arrives once ready |

## How it works

When a disc image (or a game folder with `bink/intro_60.bik`) plays,
Halo 2's own intro plays on the TV once the game's code is done: `intro.ts`
plays it, decoded frame by frame in the page's worker
([web-play.md](web-play.md), "The intro movie"), and `introState.ts` holds
its rules.

- The order: the disc is read, then the runtime is fetched and
  default.xbe lifted (or taken from the browser's cache), each a step lit
  on the TV's CD player ([web-room-install.md](web-room-install.md)). Through all of it
  the movie is `waiting` and the page's menu and keys are as without it.
- The race: the movie opens at the launch: the runtime has taken the
  boot, LiftedGame's `run` stage (`Booted the machine` from
  `gameWorker.ts`, logged once `h2rt_init` returned 0), and the install has
  shown on the CD player for `CD_HOLD` (1.5 s, by-eye) (`bootFlow.ts`
  `launches`, `Home.tsx` `launching`, `bootIntro`). The compiled module
  (`Compiled the lifted module`, the `boot` stage) lights the CD player's
  start step but does not launch: a boot the runtime refuses fails on the
  CD player with no black and no movie before it. A game whose code is cached boots in under a second, so
  without the hold the movie would start while the camera is still on its
  way to the TV. A first picture before the launch is counted at the
  launch, after the movie opens. It has
  `INTRO.firstFrame` (1.5 s) from there for its first frame. Meanwhile the
  TV's dashboard goes from the CD player to the launcher's black
  (retail's theLauncherLevel, `Home.tsx` `launching`), and `Room.film`
  takes the tube from it at the first frame. In time, the TV plays the
  movie; too late, or failed, the black stays as it does without a movie,
  and the movie does not come in after. A first picture with no boot seen means no movie.
- The picture is a `THREE.DataTexture` in the dashboard's place on the
  tube (`Room.film`), fed each frame at the file's rate; its mean colour is
  the TV's light on the room. The sound comes from the set: the decoded
  chunks are scheduled one after another as `AudioBufferSourceNode`s
  through the TV's panner (`RoomSound.stream`), so they follow the room's
  mute and hush. The picture keeps to the sound's clock.
- While it plays, a thin line and the step under way (the CD player's
  lit row, `detailOf`, with its percentage) sit along the window's foot (`.land-intro`).
  The page's menu is hidden and its keys paused; Escape, B and the Back
  button still go back.
- Skipping: Enter, Space, a click or a tap, or A or Start on a pad skip
  the movie only once loading is at 100%, the game's first frame in
  (`onStage("picture")`). Before that nothing says skipping exists; at
  100% the line under the TV is the skip prompt, "Press Space to skip" on
  a computer ("Prompts").
- When the movie ends or is skipped, the game's picture arrives on the
  glass (`arrive("tv")`) if it is ready. A movie that ends before the game
  is ready gives the tube back to the launcher's black until it is.
- No movie: without the live room, with reduced motion, without an intro
  on the disc, or with a module built without its `movie` feature. The
  launcher's black holds from the boot until the game's picture arrives.
- A retry: "Try <name> anyway" for a disc whose last boot broke
  ([web-play.md](web-play.md), "A disc that broke") plays no movie and has
  no launcher's black: the CD player's install, its start step lit, stays
  on the TV until the game's picture takes it (`introWanted`, `launches`).
- A failure before the game's picture (the runtime's refusal, a trap on
  step 0) ends the launch and cuts the movie, racing or playing
  (`Home.tsx` `gameFailed`): the TV goes back to the CD player with the
  failure's TellUser at once.

## Prompts

The page's own prompts name what the visitor presses on the input used
last (`prompt` and `deviceOf` in `pageInput.ts`, fed by the listeners
`Home.tsx` already has): "Press Space to start" and "Press Space to skip"
after a key or the mouse, "Press start" and "Press start to skip" after a
pad, "Tap to start" and "Tap to skip" after a touch. Before any input a
device whose every pointer is coarse is touch (`firstDevice`). Inside the
game the runtime picks its button prompts by the same rule
([web-runtime.md](../../runtime/web-runtime/web-runtime.md), "Input").

## Not verified

- The movie has not played in a browser: its decode rate in wasm, whether its first frame beats `INTRO.firstFrame` from the boot on a disc read from a local file, the sound's sync with the picture, and the picture's orientation on the tube are unchecked.
