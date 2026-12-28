# Getting started

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/src/ui/guide.rs` and `app/guide.rs`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Four steps take you from your disc to playing something you changed. **Home > Getting started** in ick has them with a button each, and ticks them as you go.

1. **Add your disc**: Asks where your Halo 2 disc is. ick reads it where it is and never changes it.
2. **Open a level**: Lists every level of your disc. Beaver Creek is a good first one: small, with a bit of everything.
3. **Change something**: Goes to the level, where anything can be picked and dragged. Drag a rock, or the sun. It is kept in a package of your own.
4. **Play it**: Goes to the level. Play is in the bar over it. ick makes the game in the background from the moment your disc is in. The first time takes a few minutes, and you can work while it does.

## Things to make

Each has a card in ick that opens the level and the editor for you. What you make goes into a package called Practice.

### A level

Put a weapon of your choice in Coagulation, move a few things, and play it a moment later.

1. Press `Shift+A` over the ground and pick a weapon
2. Press a thing and drag it
3. Keep it with `Cmd+S`
4. Play it with `F5`

Its editor: [Level](level.md). Needs: the game, only for the last step.

### A building

Have a few buildings made of the game's own pieces, pick one, and stand it by the wheel in Zanzibar.

1. Pick a style and press **Make buildings**
2. Press a picture to take that one in hand
3. Press **Place** to stand it in the level
4. Walk through it with `F5`

Its editor: [Building](building.md). Needs: the game, only for the last step.

### Sky and fog

Turn Beaver Creek to evening, lay mist along the river, and look at it from the bridge.

1. Drag the sun over **The day**
2. Press `M` and drag the ring of the fog nearer
3. Press **Lay mist**, then drag its arrow up or down
4. Keep it with `Cmd+S`

Its editor: [Sky, weather, fog and light](sky.md).

### A model or a vehicle

Take the Warthog apart: other parts, another look, and how much it stands before it breaks.

1. Press **New from this** and name your look
2. Press a cell and pick another version of a part
3. Press `2`, pick a part, and set how much it stands
4. See it in the game with `Cmd+Enter`

Its editor: [Model](model.md). Needs: the game, only for the last step.

### Colours and textures

Give Lockout another season: its sky, lights and pictures in other colours, as one step you can take back.

1. Pick what to change: sky, lights, pictures
2. Pick a set of colours
3. Drag the line over the picture for before and after
4. Keep it with `Cmd+S`

Its editor: [Picture](picture.md).

### A sound

Take a door of the game, trim it, take the quiet end off, and hear it on the door in Zanzibar.

1. Drag over the quiet end and press `Delete`
2. Fade the start in with `[`
3. Even it out with `N`
4. Keep it with `Cmd+S`, then press **Hear it in the game**

Its editor: [Sound](sound.md). Needs: the game, only for the last step.

### A voice line

Type something nobody ever said, hear a few takes of it, and keep the best one.

1. Get the voice ready under **Set up**
2. Type the line and press `Cmd+Enter`
3. Go through the takes with `Left` and `Right`, and keep one with `Enter`
4. Open **Lips** and press **From the words**

Its editor: [Voice and lips](voice.md). Needs: a voice set up on this computer, or your own key for the announcer's lines.

### A cinematic

Begin with two shots of Ascension and a cut between them, and bring somebody in.

1. Look where you want and press `C` for a shot
2. Drop a person on the timeline, then a line on them
3. Play it here with `Space`
4. Play it in the game with `Cmd+Enter`

Its editor: [Cinematic](cinematic.md). Needs: the game, only for the last step.

### A HUD

Move the shield bar, and see it on every shape of screen before you play with it.

1. Drag a piece, or move it with the arrows
2. Press **Every shape** to see it on every screen
3. Hold `B` to see what was there
4. Press **Hold it in the game**

Its editor: [Menus and HUD](hud.md). Needs: the game, only for the last step.

### A game type

Start from Slayer, change what a point is worth, and play a round of it.

1. Change a number in **Options**
2. Run its tests with `F9`
3. Keep it with `Cmd+S`
4. Send it to a game with `Cmd+Enter`

Its editor: [Game types](game-types.md). Needs: the game, only for the last step.
