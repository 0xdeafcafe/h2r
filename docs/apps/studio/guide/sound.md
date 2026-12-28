# Sound

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/sound.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Cut and mix one sound on tracks, put it into a sound of the game or make a new one, and hear it there. Your files are never written over: each change is a line in a list, and the sound is made again from the file.

**To open it:** **New > Sound**; **Edit on tracks** on any sound; a WAV or FLAC dropped on ick.

## What is where

- **The bar**: Play, repeat, cut, fades, a new track, bring one in
- **Change**: Louder, pitch, longer, backwards. You hear it as the number moves
- **What is picked**: Drag over a waveform. With nothing picked, a change is on every clip
- **A track**: Its volume, off, or played alone. **Record** puts your voice on the picked one
- **Goes into**: Which sound of the game, which take, how far it carries
- **In the game**: Hear it from a distance you choose
- **Finished sound**: Volume and loudest point of the whole mix
- **Status bar**: How much is picked, and whether anything is cut off

## Things people do first

1. **Bring in a sound**: Drop a WAV or FLAC on the window, press **Import**, or drag a sound from the Library.
2. **Trim it**: Drag over the waveform and press `Delete`, which closes the gap. `Shift+Delete` leaves silence. `K` keeps only the stretch.
3. **Smooth it**: `[` fades in, `]` fades out, or drag a clip's top corner. `X` fades one clip into the next.
4. **Set the level**: `Up` and `Down` change it by 1 dB. `N` brings each clip's loudest point to -1 dB.
5. **Record**: `Shift+R` opens the microphone. Do a few takes, pick the best parts of each, and take the hum out.
6. **Put it in the game**: Drag the game's sound onto **Goes into**, choose the take and press `Cmd+S`. Start the level with **Play**, then press **Hear it in the game**.

## What Cmd+S keeps

The finished take as a .wav, the tracks, and the files they use. They open again with the sound.

## What the game can't do

- It has only the sounds it was started with. Save, then press **Play** again before you listen.
- It plays at 22,050, 32,000 or 44,100 Hz, in 16 bits. Anything over 0 dB is cut off, and the save says how much.
- It picks one of a sound's takes each time. You save over one, and the others stay.

## What ick can't do yet

- Save over a sound of a level that is not open. Open its level first.
- Make a looping sound the level does not have. Its tag can't be made here.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Space` | Play it, or stop |
| `Shift+Space` | Stop, and leave the playhead there |
| `L` | Repeat, or not |
| `J` | Hear the loop join, or stop |
| `Left` | The playhead or the picked clips earlier |
| `Right` | The playhead or the picked clips later |
| `Shift+Left` | The end of the stretch earlier |
| `Shift+Right` | The end of the stretch later |
| `Home` | To the start |
| `End` | To the end |
| `I` | The part that repeats starts here |
| `O` | The part that repeats ends here |
| `Cmd+A` | Pick all of it |
| `Cmd+X` | Cut what is picked |
| `Cmd+C` | Copy what is picked |
| `Cmd+V` | Paste at the playhead |
| `Cmd+D` | Copy it after itself |
| `Cmd+B` | Cut the clips at the playhead |
| `Delete` | Delete what is picked |
| `Shift+Delete` | Leave silence there |
| `K` | Keep only the stretch |
| `[` | Fade in |
| `]` | Fade out |
| `X` | Fade across |
| `R` | Reverse |
| `Shift+R` | The microphone, then a take, then its end |
| `N` | Even out |
| `V` | Volume lines of clips, of tracks or none |
| `P` | A volume point at the playhead |
| `G` | The picked track's spectrogram, or its waveform |
| `Up` | One dB louder |
| `Down` | One dB quieter |
| `Alt+Up` | The picked clips to the track above |
| `Alt+Down` | The picked clips to the track below |
| `M` | Turn the picked track off or on |
| `S` | Play the picked track alone |
| `T` | A new track |
| `Cmd+I` | Import a sound |
| `F` | Fit what is picked, or all of it |
| `Escape` | Stop, or pick nothing |

## Read next

- [Voice and lips](voice.md): a line for somebody, and their mouth
- [Packages](packages.md): where the sound is kept, and sharing it
