# Cinematic

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/cinematic.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Make a short scene: shots from a camera, people who act and talk, music and titles on one timeline. A scene from the disc can be copied and changed. The disc stays as it was.

**To open it:** **New > Cinematic**; **Animate > New cinematic**; **Level > Cinematics**.

## What is where

- **Cinematic**: Shots, people, marks, titles and sound
- **The picture**: Through the camera, over the whole level, or both
- **Timeline**: A row for the camera, each person, sound and titles
- **Properties**: What is picked
- **Comes in**: How one shot follows another: a straight cut, a move or a fade

## Things people do first

1. **Take a shot**: Look where you want and press `C`.
2. **Bring people in**: Drop a person on the timeline, then drop a line on them.
3. **Play it**: `Space` plays it here. `Cmd+Enter` plays it in the game, and `Esc` comes back.
4. **Set timings**: Drag the line between two shots. `Cmd+B` splits what is picked.
5. **Change a scene from the disc**: Press **Make it mine**.

## What Cmd+S keeps

Your scene with its shots, people, words and sounds, in your package.

## What the game can't do

- Some scenes can only be played from the start.
- Skipping a scene from the disc is decided by the level's own instructions.

## What ick can't do yet

- Hide people behind walls in its own picture. They are drawn over the level.
- Play the full mix of sounds here. Only the game does that.
- Show titles and fades over the picture for a scene from the disc.
- Rename a camera point or a mark.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Space` | Play it here, or stop |
| `Cmd+Enter` | Play it in the game from here |
| `C` | A shot from here |
| `T` | A title here |
| `1` | See the shot |
| `2` | See the level |
| `3` | See both |
| `PageUp` | The shot before |
| `PageDown` | The shot after |
| `Home` | To the start |
| `End` | To the end |
| `J` | The key or edge before |
| `L` | The key or edge after |
| `K` | A key here on the picked track |
| `Cmd+B` | Split what is picked here |
| `M` | Turn the picked track off or on |
| `Shift+M` | A mark here |
| `Shift+L` | Shape the mouth of the picked line or face |
| `I` | The part that repeats starts here |
| `O` | The part that repeats ends here |
| `F` | Show what is picked, or all of it |
| `G` | Draw the thirds and the safe areas, or not |
| `Cmd+D` | Duplicate what is picked |
| `Delete` | Delete what is picked |
| `Escape` | Stop it in the game, or playing somebody there |

## Read next

- [Voice and lips](voice.md): lines for your people
- [Rig and animation](rig.md): movements for them
- [Sound](sound.md): music and noises
