# Motion capture and your face

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/mocap.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Act something out in front of your Mac's camera, and a character does it. Your face can speak a line for one too. The pictures stay on your Mac and are never sent.

**To open it:** **Animate > New motion capture**; **Act it out** over a character's clips; **My face** on a spoken line.

## What is where

- **Set up**: Which camera, or which video, and who you become
- **Record**: You and the character side by side
- **Clean up**: The takes, and what the camera had to guess
- **Put it in the game**: Which clip of his it becomes, and how it joins the ones before and after

## Record a movement

1. **Choose who you become**: Pick a character under **Set up**.
2. **Stand back**: Your whole body has to be in the picture. ick says what it can't see.
3. **Record**: Press `Space`. It counts to five. `Space` stops it, and it stops by itself when you walk off.
4. **Use a video instead**: Drop an MP4 or MOV on the page.
5. **Clean it up**: Under **Clean up**, hold the feet still and take the shake out. `G` goes to the next guess, `F` fixes that joint by hand, `T` trims to the action.
6. **Keep it**: Replace one of his clips or add a new one, look at **Check** for a warning, then press **Save**.

## Give a line your face

1. **Open the line**: Pick a spoken line in the **Library**, then **My face**.
2. **Begin still**: Close your lips for a second, then open your mouth wide for a second. Your face is measured by both.
3. **Say the line**: It stops when you stop talking.
4. **Mix it**: Say what each part comes from: your lips, the words of the line, or how loud it is.
5. **Keep it**: **Put it in the line**, then save.

## What Cmd+S keeps

The clip or the mouth, in your package. Your takes keep where your joints were, not your picture.

## What it can't do

- It needs a Mac. On Windows and Linux, bring a clip in from a file on the clip's page.
- One person at a time.
- What the camera can't see is a guess, such as a hand behind your back.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Motion capture**

| Keys | What they do |
|---|---|
| `1` | You and the character side by side |
| `2` | The character over you |
| `3` | You large, the character small |
| `4` | The character large, you small |
| `Space` | Record, stop, or play the take |
| `Escape` | Throw the recording away |
| `Home` | To the start of the take |
| `End` | To the end of the take |
| `,` | A frame back |
| `.` | A frame on |
| `G` | The next part the camera guessed |
| `L` | The guess looks right |
| `F` | Fix a joint by hand |
| `N` | The next joint, while one is fixed by hand |
| `T` | Trim to the action |
| `O` | Yours, or the one it takes the place of |
| `B` | Show the bones |
| `M` | Left is right, as in a mirror |

**My face**

| Keys | What they do |
|---|---|
| `1` | You and the character side by side |
| `2` | The character over you |
| `3` | You large, the character small |
| `4` | The character large, you small |
| `Space` | Record, stop, or play the take |
| `Escape` | Throw the recording away |
| `Home` | To the start of the take |
| `End` | To the end of the take |
| `,` | A tick back |
| `.` | A tick on |
| `G` | The next guess |
| `K` | Cut the stretch here |
| `P` | Show the points of your face |
| `M` | Left is right, as in a mirror |
| `T` | Show the line over the picture |
| `Enter` | This guess looks right |

## Read next

- [Rig and animation](rig.md): change the clip by hand
- [Voice and lips](voice.md): the line they say
- [Short film](short-film.md): put it in a video
