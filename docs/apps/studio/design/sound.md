# Sound

Status: Planned. One sound as tracks of waveforms: cut it, mix it, put it into
a sound of the game and hear it there.
Code: `crates/tools/sound-edit/src/project.rs` (`Project`), `crates/tools/sound-edit/src/mix.rs` (`Mixer`), `crates/apps/studio/src/ui/kit/timeline.rs` (`Timeline`).
Switch: none.

```text
 [play] [loop]  0:01.284 / 0:04.310 | cut copy paste | silence fade in, out, across | [Change v]   snap  zoom | Import  Save
+---------------+--------------------------------------------------------------+  +-----------------------+
| 1.284 of 4.31 | 0         0.5   v      1.0        1.5         2.0            |  | Goes into             |
| Voice         | +-door_open_1----|--------+  +-door_open_1-----------------+ |  |  Sound   door_open    |
|   -3.0 dB     | | .:|||||||:.    |  .:||: |  | ::|||||||||:..              | |  |  Take    2 of 4       |
| Hum           | +-hum------------#########--------------------------------+  |  |  Class   object doors |
|   mute  -12dB | | ||||||||||||||||#######|||||||||||||||||||||||||||||||||   |  |  Full to   2 units    |
|               |                  0.30 s picked                               |  |  Gone by   30 units   |
| + Track       |                                                              |  | In the game           |
|               |                                                              |  |  From  10 units  Hear |
+---------------+--------------------------------------------------------------+  +-----------------------+
 0.300 s of 2 tracks. Delete closes the gap, Shift+Delete leaves silence.     44,100 Hz  2 voices short of 0 dB
```

A sound opens here from its tag, a take at a time, from a package's sound and
from a file. The file is never written over: a change is a line in a list, and
the sound is made again from the file each time.

## Hands on it

| Gesture | Does |
|---|---|
| Drag over a waveform | Picks a stretch of time, on every track it passes. Its edges catch on the ends of clips while **Snap** is on |
| Shift and a click | Takes the nearer edge of the stretch there |
| Drag a clip by its name | Moves it, and to another track up or down |
| Drag a clip's end | Shows more or less of its file |
| Drag a clip's top corner | Fades it in or out |
| Click or drag on the ruler | Puts the playhead there. It is heard as it is dragged |
| Shift and a drag on the ruler | Sets the part that repeats |
| Right click | Everything that can be done there |
| Drop a WAV or a FLAC | Adds it to the track under the pointer, or a new one |
| Drop a sound from the Library | The same, with that sound's first take |

Every drag is one step of Undo. Escape puts back what is in hand.

## What a change is on

The stretch, when there is one. Else the clips that are picked. Else every
clip. A clip that is partly in the stretch is cut at its edges first, so the
rest of it stays as it was.

| Change | Does | Asks |
|---|---|---|
| Cut, Delete | Takes it out and closes the gap on those tracks | |
| Silence | Takes it out and leaves the gap | |
| Keep only this | Takes out everything else on those tracks | |
| Fade in, Fade out | From or to silence across all of it | |
| Fade across | Two clips that meet or overlap turn into one another, over the stretch or 20 ms | |
| Volume | Louder or quieter | dB |
| Even out | The loudest point of each clip goes to a level | dBFS, -1 |
| Pitch | Higher or lower, the same length | Semitones |
| Stretch | Longer or shorter, the same pitch | Percent of its length |
| Reverse | Plays it backwards | |

A change that a clip has shows on it in **Properties**, where it can be turned
off, changed or taken away.

## Goes into

| Field | Is |
|---|---|
| Sound | The game's sound this is saved over, or the name of a new one. Picked from every sound of the level |
| Take | The game picks one of a sound's takes each time it plays. This one is saved over, the others stay |
| Pitch range | Some sounds have other takes for other pitches. A sound with more than one is not saved over, and it says so |
| Class | What kind of sound it is. The game sets its loudness, what it ducks and how many play at once by it |
| Full to | How near it is at its loudest |
| Gone by | How far away it is silent |
| Pitch each time | How much higher or lower it may play each time, so it does not sound the same twice |

Distances are in world units, with metres beside them. A field left alone
keeps what the sound has.

**From** is a distance. Play in the editor turns the sound down as the game
does at that distance. **Hear it in the game** plays it there from an object
that far in front of the player. The game plays what was built last, so the
button builds the level again first when the sound has changed.

## Saves

| Into the package | Is |
|---|---|
| `sources/sounds/<name>/<name>-<take>.mix.yaml` | The tracks, with every change |
| `sources/sounds/<name>/parts/` | The files they are made from |
| `sources/sounds/<name>/<name>-<take>.wav` | The finished take, as the build reads it |

The saved tracks open again with the sound. Nothing is saved until **Save**.

## States

| State | Shows |
|---|---|
| Nothing in it | "Drop a sound here", with **Import** |
| A file is being read | Its place in the lane, with progress |
| A change is being worked out | The clip is heard as it was, and the status bar says how many are left |
| Too loud | The finished sound would be cut off at its loudest: how many samples, in the status bar, with **Even out** |
| No device to play on | The reason, in the status bar. Everything else works |
| Not saved | A dot on the tab |

## Keyboard

| Key | Does |
|---|---|
| Space | Plays and stops |
| L | Repeats the marked part, the stretch or all of it |
| Left, Right | The playhead by a hundredth of a second, or the clips that are picked. With Shift, the edge of the stretch |
| Home, End | The start, the end |
| I, O | The start and the end of the part that repeats |
| ⌘A | Picks all of it |
| ⌘X, ⌘C, ⌘V | Cut, copy, paste at the playhead |
| ⌘D | Copies what is picked after itself |
| ⌘B | Cuts the clips at the playhead |
| Delete, Shift+Delete | Takes it out, and closes the gap or leaves silence |
| [ and ] | Fade in, fade out |
| X | Fade across |
| R | Reverse |
| N | Even out |
| Up, Down | One dB louder, one quieter |
| M, S | Mutes the track, plays it alone |
| T | A new track |
| ⌘I | Import |
| F | Fits the stretch, or all of it |

## Calls

`mix.*` do all of this on the sound in front, and each is a step the person
can undo ([the calls](../../../tools/sound-edit/sound-editor.md#the-agent-api)).

## Not here

A sound that loops with a start and an end is the music editor's (`lsnd`). The
mouth that goes with a line is made again when the take is saved, and drawn by
hand in the sound's own tag.
