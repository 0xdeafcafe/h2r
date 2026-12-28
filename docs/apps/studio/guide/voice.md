# Voice and lips

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/voice.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Write a new line for somebody, have it said, keep the best take and move their mouth to match. A take is one try at saying it. The game's own lines are never removed. The voice is a made one, not the actor's. Lines for the announcer are made by Fish Audio, an outside service, with your own key.

**To open it:** **New > Voice line**; **Lips** on a line's sound.

## What is where

- **Lines**: The level's lines and the ones you made
- **Set up**: The steps that get a voice ready
- **Teach**: The recordings a voice learns from, and a sample as it goes
- **The new line**: Its words, and **Say it**
- **This line**: Its name, what it replaces, subtitle and lips
- **The takes**: Each try, to hear and keep
- **Wave and Lips**: A line's sound, and the face that says it

## Things people do first

1. **Get a voice ready**: Press `2` and work down the steps. To teach one, press `3`, tick what it learns from and press **Teach**. It needs about ten minutes of clear speech, and permission from whoever is speaking.
2. **Say a line**: Type it and press `Cmd+Enter`.
3. **Compare**: `Left` and `Right` move between takes. `C` plays a real line, then yours.
4. **Keep one**: Press `Enter`.
5. **Fix the mouth**: In **Lips**, press **From the words** or **From the sound**.

## What Cmd+S keeps

Kept lines, their words and their mouth movements, in your package. Other takes stay on this Mac.

## What the game can't do

- It keeps how open the mouth is and the face's movements, not every mouth shape.
- A speaker with no face only moves their jaw.

## What ick can't do yet

- Correct the words it wrote down from the game's lines.
- Add words on screen for lines people shout in a fight.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Voice**

| Keys | What they do |
|---|---|
| `Space` | Play what is picked, or stop |
| `Enter` | Keep the take, open the line, or tick it |
| `Cmd+Enter` | Say the line |
| `Left` | The take before |
| `Right` | The take after |
| `Up` | The line above |
| `Down` | The line below |
| `A` | Say the take again |
| `C` | Hear it beside a real line |
| `N` | Start another line |
| `1` | Show the lines |
| `2` | Show the steps that set it up |
| `3` | Show how it is taught |
| `Delete` | Remove the picked line |
| `Escape` | Stop the takes, or what plays |

**Lips**

| Keys | What they do |
|---|---|
| `1` | The sound itself |
| `2` | The mouth that says it, from its wave |
| `Space` | Play it here, or stop |
| `Home` | To the start |
| `End` | To the end |
| `,` | A tick back |
| `.` | A tick on |
| `J` | The key before |
| `L` | The key after |
| `K` | Key how open it is here |
| `I` | The part that repeats starts here |
| `O` | The part that repeats ends here |
| `F` | Show all of it |
| `Delete` | Take away the keys picked |
| `Escape` | Let go of the keys, the shape, then the word |
| `3` | Your own lips on the line |

## Read next

- [Motion capture and your face](mocap.md): your own face on the line
- [Sound](sound.md): trim and mix a take
- [Cinematic](cinematic.md): put the line in a scene
- [Packages](packages.md): share what you made
