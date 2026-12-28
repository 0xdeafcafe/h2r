# Sound

Status: Built. One sound as tracks of waveforms: cut it, mix it, put it into
a sound of the game and hear it there.
Code: `crates/apps/studio/src/ui/screens/sound/` (`Sound`; `line.rs` has the volume lines), `crates/apps/studio/src/app/mixes.rs` (`Mix`, `MixAction`), `crates/apps/studio/src/app/mixes/{edit,ears,files,look,loop_save,looping,open,play,record,save}.rs`, `crates/platform/audio/src/input.rs` (`Microphone`), `crates/apps/studio/src/api/mix.rs`, `crates/apps/studio/src/ui/kit/timeline.rs` (`Timeline`), `crates/apps/studio/src/ui/kit/timeline/sweep.rs` (`Stretch`, `Wave`), `crates/tools/sound-edit/src/project.rs` (`Project`), `crates/tools/sound-edit/src/mix.rs` (`Mixer`).
Tests: `crates/apps/studio/src/ui/screens/sound/tests.rs`, `crates/apps/studio/src/app/mixes_tests.rs`, `crates/apps/studio/src/api/tests/mix_tests.rs`, `crates/apps/studio/src/headless/walks/sound.rs`.
Switch: none.

```text
 Edit  Record  In the game  |  Fade in  Fade out  Silence  Louder  Keep only this  Take out the noise  Change
 Start  Play  End  Repeat   |  Speed  Snap                                                     Zoom  Fit
 +--------------+--------------------------------------------------------------------------------------+
 | Labels       |  button       gives way                                    slams                     |
 | Gate     M S |  [=========================waveform=============================]                    |
 | Hum      M S |        [~~~~~~~~~~~~~~~~~~~~~~~~~~~~]                                                |
 +--------------+------------------------------+---------------------------------+---------------------+
 | Effects     On Gate     After  Before      Same loudness for both                                   |
 | EQ                    5 points             EQ response                        Point                |
 | Add an effect                               Before / After spectra            Shape  At  By  Width  |
 +-----------------------------------------------------------------------------------------------------+
```

A disc tag opens a view of Sound. The view keeps its tag address. The
middle of the document and its docks follow one selection.

| View | Left | Document | Below | Properties |
|---|---|---|---|---|
| Wave (`snd!`) | [The tree](#the-tree) | One wave per channel on a 24-point ruler beside a 160-point name rail | Takes, 220 high to start, with 36-point rows for levels, length, playback chance and mouth ticks | Take, playback, carrying distance, encoding, replacement and preview |
| Lines (`udlg`) | Search the recorded lines by name or sound | The chosen line's Wave | Takes of that line | Character, linked sound, take and playback |
| Music (`lsnd`) | [The tree](#the-tree), with tracks, pieces and occasional sounds | Graph with waveform previews of the main and alternate paths, or Waves along those paths | Takes and, on desktop, a 248-point Timeline rehearsal with a 24-point ruler and 34-point waveform rows | Piece, track and rehearsal settings |
| Edit | Library available from the edge | Editable clips, labels, volume lines and sample pencil | Effects and Takes | Selection and destination available from the edge |
| Record | Microphone | Meter, growing take, recorded takes, Best parts and cleanup comparison | | Clean it up and Properties |
| In the game | What is it? | Textured level from above with distance rings and listener | Takes and Effects | Sound destination, playback and variation |

`disc.rs` reads the dialogue's assigned vocalisations and follows their
sound references. `ui/sound.rs` reads the takes and their levels once for
the panes. A missing recording leaves the settings and readable takes
available. On desktop a sound held by another map plays from there.
Properties names the map to open for editing.

In `wave.rs`, drag across the wave to select a stretch on all channels.
**Play** hears that stretch or starts at the playhead.
**Edit on tracks** carries the selection across without an edit. A take
with an existing edit opens where it was left. Select on those tracks to
change it further. Package sounds and files open on tracks too. Save keeps
the changes in the package and leaves the source file intact.

The browser plays takes and edits tracks. Record, Voice and the combined
music rehearsal need the desktop. **Download it** gives the finished sound
as a WAV. Save puts the sound and its tracks in
the package in the page's own files
([web-editor.md](../../studio-web/web-editor.md#saving)).

### The tree

The pane at the left of a disc sound or loop (`tree.rs`).

| Part | Is |
|---|---|
| **Add** | An empty sound on tracks, or a file in the picked take's place |
| Search sounds | Narrows the takes, what plays it and the folder. A folded group opens while it is searched |
| Filter | Hides or shows the takes, **Played by** and the folder |
| Takes | Each take with its length. A click puts it on the timeline |
| A loop | In place of the takes: each track with its pieces, then **Now and then** |
| Played by | What names the sound, and the levels that hold it. A click opens it. A long list ends in **Show all of them**, which opens the Used by pane |
| The folder | The other sounds beside it on the disc |

### Playing and changing a take

The row over the wave:

| Control | Does |
|---|---|
| To the start, Play, To the end, Go round | Moves the playhead, plays the stretch or from the playhead, repeats it |
| Speed | How fast it plays here. The game plays it at its own speed. It is off while the take goes round, and Go round is off at another speed |
| Snap, Split | Catches a drag on the ends and the playhead. Split cuts the take on its tracks |
| Wave or Pitches | Draws the waveform, or which notes are in the take |
| Seconds or Frames | What the ruler counts in |
| Record, Copy, Paste, Fit | Record opens the tracks and turns the microphone on. Paste puts what was copied at the playhead |

The changes in the bar open the take on its tracks and are one step of Undo
there:

| Change | Is on |
|---|---|
| Cut, Keep only this, Silence | The stretch, which they need |
| Fade in, Fade out, Louder (3 dB) | The stretch, or the whole take |
| Even out | The whole take, to -14 LUFS with no sample over -1 dB |
| Join the ends | Marks the stretch, or the whole take, as the part that goes round |
| Volume line | Opens the tracks with a line over the wave |

A take that already has edits is not cut by its place on this page: Split,
Paste, Join the ends and a change to a stretch say to pick the part on its
tracks.

The Takes table plays a take from its row. **Changed** names what an open
edit does to it.

In Properties, the take's volume and the sound's kind, pitch, **Full up to**
and **Gone at** are changed where they are shown, and the change opens the
take's tracks. A distance the kind of sound sets is shown and not changed. The
take's name and how often it plays, and the sound's own volume and how much it
varies, are shown only.

### Changes to this take

On the tracks, Properties lists the fades, volume and effects of each clip.
A tick takes one off and puts it back as it was (`side/changes.rs`). Each press
is a step of Undo. A fade or volume that is off is remembered until the editor
closes. An effect keeps its own switch in the saved project.

Opening a WAV item from a package opens its Sound document. It reads the saved
project beside the item when there is one, otherwise it puts the source and its
saved edits on one track. Opening the same item again focuses that document.

## Hands on it

| Gesture | Does |
|---|---|
| Drag over a waveform | Picks a stretch of time, on every track it passes. Its edges catch on the ends of clips while **Snap** is on |
| Click on a waveform | Puts the playhead there and picks the clip |
| Shift and a click | Takes the nearer edge of the stretch there |
| Drag a clip by its name | Moves it, and to another track up or down |
| Drag a clip's end | Shows more or less of its file |
| Drag a clip's top corner | Fades it in or out |
| Click on a volume line | Adds a point, which the same drag moves. A double click beside the line adds one there |
| Drag a volume point | Moves it. Shift keeps it level or upright. It stops short of the next one |
| Select Draw samples or press D | Opens the picked clip at sample scale. Arrow keys move between sample points or adjust their amplitude |
| Drag over the sample dots | Draws a stroke on the clip. Page Up or Page Down brings the next group into view |
| Press Labels or an existing label | Names the stretch or playhead, or edits and removes a label |
| Click or drag on the ruler | Puts the playhead there. It is heard as it is dragged |
| Shift and a drag on the ruler | Sets the part that repeats |
| Right click | Everything that can be done there |
| Drop a WAV or a FLAC on the window | Adds it at the playhead, on a track of its own |
| Drop a sound from the Library | Adds its first take to the track under the pointer |

Every drag is one step of Undo. Escape puts back what is in hand.

The transport keeps playback speed, repeat, snapping and zoom with the
open sound. Speed changes the rate of audition. It leaves the edit intact.

## What a change is on

The stretch, when there is one. Else the clips that are picked. Else every
clip. A clip that is partly in the stretch is cut at its edges first, so the
rest of it stays as it was.

A gap that closes moves what is later on the same tracks. The part that
repeats goes with it when no other track has a clip.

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

Those that ask open a small panel under the bar. The sound changes as the
number does, and **Keep** or **Put back** ends it.

## Volume lines

**Volume lines** draws how loud each clip is along its length, or each track,
over the waveforms. One kind is on show at a time, so a press is never on the
wrong one.

| Part | Is |
|---|---|
| The line | Straight in dB between its points, level before the first and after the last |
| Up the track | 12 dB at the top, no change four fifths up, -36 dB a fifth up and silence at the foot. A drag catches on no change |
| A clip's line | On top of its volume and its fades. It moves with the clip and is cut with it, and the waveform is drawn as loud as it is heard |
| A track's line | On top of its clips' own |
| Properties | **Volume point** has the picked point's level and time as numbers. Clip and Track say how many points there are and clear them |

## Spectrograms

The switch at the right of a track's name shows which notes are in its sound,
in place of the waveform: low ones at the foot, loud ones light. Every gesture
is the same on it, and volume lines are drawn over it.

| Part | Is |
|---|---|
| Up the track | The frequencies are written beside it, as many as there is room for. A taller track (drag its name's foot) has more |
| **Up it goes**, in Track | As they sound (mel), octave by octave, or evenly. It is for every track that shows one |
| The colours | From -100 dB, dark, to 0 dB, light. A clip's volume, fades and volume line are in it |
| Dark parts that fill in | It is worked out a few milliseconds a frame, from the left |

A spectral edit names a clip, a stretch in frames and a band in Hz.
Spectral gain applies within both bounds.

Pencil edits interpolate the
pieces between sample points on the chosen channel. Both stay in the
clip stack, so each edit can be bypassed or undone. Zero snap searches
the heard clip for a crossing near a cut.

## Labels and timeline edits

| Action | Does |
|---|---|
| Label | Names a point or stretch. Labels keep their place through timeline-wide ripple edits and follow a stretch when it is on the only populated track |
| Export labels | Writes selected labelled stretches as individual WAV files in a chosen folder. A point ends at the next label start or the end of the sound |
| Repeat | Places any number of copies of the stretch or picked clips after the original in one step |
| Split at silence | Splits at the edges of quiet stretches that meet a level and minimum length |
| Shorten silence | Keeps the chosen amount of quiet and closes the excess gap |
| Align | Lines up the selected clip starts or ends at a frame |
| Join | Renders the selected clips of a track into one new source at their existing start. Undo restores the original clips |
| Convert | Makes a source for the picked clip at a chosen sample rate and channel count. The project keeps its timeline rate |
| Generate | Adds a tone, seeded white noise or an exponential sweep as a new mono clip at the playhead or a chosen frame |

Timeline edits refer to project frames. A sample stroke or spectral edit
uses frames within its clip. Export accepts mono and stereo WAV at rates
from 8 to 192 kHz.

## Looping sounds

Music, engines and alarms are looping sounds (`lsnd`). Each track of one plays
a start, a loop round and round, and an end when it is stopped, and each part
is a sound of its own. Here the three are one sound, laid end to end with the
loop marked, and Save cuts it there again.

```text
 0         1.0        2.0        3.0        4.0
           [============loop=============]              ruler
 +-Start---+-Loop------------------------+-End-----+
 | .:||||: | ||:|||:||:|||:||:|||:||:||| | ||::..  |
 +---------+-----------------------------+---------+
```

| Part | Is |
|---|---|
| Open one | In Music, pick a track and choose **Edit the whole loop** in Properties, or choose **Edit piece** for just the selected recording |
| Goes round from, Up to | Where the loop starts and ends: the part that repeats. Dragged on the ruler, typed here, or I and O |
| **Go round this**, in Change | Makes the stretch the loop |
| Blend | How many ms of the loop's end turn into its start. It hides a jump |
| The join | The last 5 ms of the loop beside its first 5 ms, sample by sample, as they are saved, and whether it clicks there |
| **Hear the join** | The end of the loop into its start, 1.5 s of each, over and over. A change is heard while it plays |
| Part, in Goes into | Which part of the looping sound this is ([Its parts](#its-parts)) |
| Start is, Loop is, End is | The sounds the parts are saved over |

The loop is saved in whole blocks of 64 samples, which is what the game's
codec has, so its end moves by up to 32.

| Refused | Because |
|---|---|
| Two different parts whose sound is the same one | One would be written over the other |
| A looping sound of another level | It is saved over in its own level. Open that one first |
| A part of a looping sound whose rows another change of the package adds or takes away | Which row is which would be a guess. Revert that change first |

A new one is made of any sound with its loop marked:

| In Goes into | Does |
|---|---|
| **It goes round** | Makes the new sound a looping one. It is there once a part is marked |
| New sound | Its path. Its parts are sounds of the package called `<path>_start`, `<path>_loop` and `<path>_end` |
| Part | Once it is saved: which part of it this is, or one more |
| Take | Which take of the loop. **One more** adds one |

With nothing before or after the loop it has no start or no end. Stopped, the
loop fades out over a fifth of a second while the end plays. The game plays it
where something names it: a Sound clip of a cinematic, a script, or a tag with
a looping sound in it.

### Rehearsing a loop

On the desktop a loop's bar and the row over its Timeline ask for what a
script asks for (`crates/apps/studio/src/ui/music.rs`).

| Control | Does |
|---|---|
| Track | Picks a track |
| **Try the other loop** | While it plays, asks for the other loop now. Stopped, puts the change on the timeline to drag. **Keep the first loop** takes it off |
| **Stop as the game would** | Asks it to stop now, and the end plays when the take is over |
| To the start, Play, To the end | Moves the playhead and plays all the tracks |
| Snap, Seconds or Frames, Show all of it | How the timeline is dragged and drawn |

### Its parts

A looping sound of the level and one of the package are given parts in the
same way. The sound in front goes into one of them:

```text
 track 1    start  [ loop ]  end         as it usually goes
              |        ^
   a script   v        |  way out
 alternate  start  [ loop ]  end
 track 2, track 3   the same, all at once
 now and then       drip ........ drip .... drip
```

| Part | Is |
|---|---|
| Track 1, 2, 3 | A start, a loop and an end. The game plays three tracks of a looping sound at once |
| Track 1, alternate | The same three, for when a script of the level turns the sound to its alternate. Its start is the way in |
| Track 1, out of the alternate | One sound, played as the track goes back to its usual loop |
| Now and then | One sound of no track, heard again and again after a wait |
| One more track, a new alternate, a new way out, One more now and then | A part it does not have. Save makes it |

One sound needs no loop marked: all of it is saved. These say how one that is
heard now and then goes:

| Field | Is |
|---|---|
| Once in, And up to | The shortest and the longest it waits, in seconds. A new one waits 5 to 15 |
| Heard | Always, not in the alternate, or only in it |
| **Take it out** | The looping sound no longer plays it. Also for a way out. The sound itself stays in the package, and the tracks here stay open |

A part that has no sound is a new sound of the package, called
`<path>_alternate_loop`, `<path>_track2_start`, `<path>_detail1` and so on. For
a looping sound in the game's `sound` folder it is in `sounds`. It is heard as
the loop's other sounds are until its Kind and distances say otherwise. The
looping sound of the level is told of it by changes in the package, called
**Sounds of** and its path. Reverting those takes all the added parts out.

## Recording

**Record** opens the recording desk. Its Microphone pane lists the local
inputs without opening them. Press the recording button or choose an input
there to arm the microphone. The meter shows the current and highest
recorded sample levels.

Press **Record** again to begin with the chosen count-in. Space starts or
keeps a take. Escape drops an unfinished take and turns the microphone off
when there is no take in progress. A switch to a different document keeps
a take already in progress and disarms the input.

| Control | What it does |
|---|---|
| What is on this Mac | Refreshes the list of capture devices |
| Count in | Waits before keeping input samples |
| Hear the rest | Plays the other tracks alongside the take. A punch excludes its destination track |
| How loud | Sets digital gain before the meter and recorded samples |
| Goes on to | Chooses the destination for the next take |
| Round again | Keeps a take at the end of the marked loop or stretch and begins another there |
| Best parts | Drag over a take to mark a range, or use **Use this part**. Play the Best parts lane to hear a draft. Drag a part's edge to move its join as the draft plays. |
| Pick for me | Proposes a take by the measured difference between signal peak and the quiet floor |
| Blend the joins | Switches short fades at the joins. The Clean it up pane sets the duration and can move a shared join to a nearby quiet point |
| Put it on the track | Applies the chosen parts in one undo step. The Clean it up pane sets their destination, start, loudness matching and whether to keep unused alternate parts |
| Clean it up | Measures the take and lays down suggested effects for the measured problems. Its rows switch individual effects. **Put it all back** removes the suggestions in one step |
| Before and after | Auditions one take on its own with or without its effects. **Same loudness for both** matches the two measured levels when possible. Drag the divider or use its arrow keys to inspect both spectrograms |

Recordings are PCM sources in the local project. The input and output clocks
supply the monitor alignment estimate. A person in the Studio window is the
only one who can open an input, including a different microphone.

`mix.record` can refresh the list or confirm the armed device without
opening anything. After a person arms it, the call can begin, keep or drop
a take. Comping, cleanup and comparison use takes already in the document.

## Properties

| Band | Has |
|---|---|
| Recording | While the microphone is on ([above](#recording)) |
| Clip | Of the picked clips, else those under the stretch: name, which take, volume, left or right, fades, **Leave it out** and effects |
| Track | Of the picked track: name, volume, left or right, **Leave it out**, **Play it alone** and effects |
| Loop | Of the part that repeats, when there is one: its ends, **Blend**, its join and **Hear the join** |
| Still needs | Of a sound with nothing in it: a take, with **Bring in**, and how far it carries |
| Goes into | The table under this one |
| In the game | How it is heard at a distance |
| Finished sound | Volume, its loudest point, **Even out** and effects |

F2 opens the picked clip or track name in Properties. Return keeps it and
Escape restores it. A refused name stays in the field with the reason beside
it (`ui::kit::rename`).

### Effects

The Effects pane shows the chain for the selected track. **On** selects a
track, a picked clip or the finished mix. Drag a row to change the order,
or focus it and press Alt with Up or Down. Its tick bypasses the effect.

**EQ** shows the mixer's filter response over logarithmic frequency.
Drag a point or focus it and use the arrows. Double-click empty space or
press Insert to add a bell. Delete removes the focused point. A drag
auditions the edit and groups the changes for Undo. **Hear only this**
plays a short audition through a band-pass around the selected point.

**Before** and **After** audition the same stretch with the chain bypassed
or active. **B** switches them while Effects has focus. **Same loudness
for both** turns the louder side down to the quieter side while listening.
The graph and **How loud** measure up to one second from the start of the
stretch or sound.

The clip, track and finished sound each have an ordered stack. Turn
individual effects on or off, reorder them, and save a stack under a name
in the project's presets. **Over a radio** and **From inside a helmet**
add editable settings for a narrow or resonant voice. Small room, large
room, cave and corridor use the reverb processor with distinct settings.

| Use | Effects |
|---|---|
| Clean | Click and pop removal, 50 or 60 Hz hum removal with harmonics, learned noise removal, de-esser, noise gate, DC offset removal |
| Shape | Gain, EQ, high and low pass, compression, limiter, peak and loudness normalisation, drive |
| Modulate | Chorus, flanger, phaser, tremolo, wah, vocoder |
| Space and channels | Echo, reverb, room settings, stereo width, mono, invert polarity |
| Time and pitch | Pitch, speed, reverse, Paulstretch, sliding speed and pitch |

The mixer runs block effects as audio plays. Preparing a whole-signal
operation, such as a stretch or loudness normalisation, is divided into
background pieces. The previous sound fades into the new one when an
edit takes effect. Offline export uses the same mixer and processors.

A block effect can hold frame-based snapshots of its parameters.
Gain interpolates in dB. Other block effects fade between the adjacent
settings' signals while both processors listen to the input. Clip points
are relative to the clip and keep their origin when it is split.

The before and after audition bypasses a chosen stack and measures both sides
over the same stretch. Where both have audible signal it turns them down
to a shared integrated loudness with peak headroom.

## Goes into

**In the game** shows the sound's destination alongside the open level.
**What is it?** reads the class, carrying distance, variation and encoding
from a matching sound in that level. Choose a reference to read these
settings from another sound of the same kind. With no level open, choosing
a kind sets the class alone.

Drag the listener to hear the sound at that distance and drag either ring
to change the carrying distance. The pitch and loudness box edits the
game's variation bounds. **Play** draws from those bounds and follows the
same draw as the bounds change. **Hear it in the game** previews the saved
sound through the paired game. The **Takes** pane measures duration and
loudness and reports play frequency once the paired game returns a take.

| Field | Is |
|---|---|
| Sound | The game's sound, or looping sound, this is saved over. Dragged from the Library |
| New sound | The path of one that is not in the level. With no path, Save calls it what its tab is |
| Pitch range | Of a sound with other takes for other pitches: the takes that are saved over are of this one. Every range keeps the pitches it plays |
| Take | The game picks one of a sound's takes each time it plays. This one is saved over, the others stay. **One more** adds a take, which **Take this take out** takes away again ([Taking out](#taking-out)). **Open that take** opens its tracks, when it was saved from here |
| Kind | What kind of sound it is, its class. The game sets how loud it is, what it turns down and how many play at once by it |
| Full to | How near it is at its loudest |
| Gone by | How far away it is silent |
| Lower by up to, Higher by up to | How far its pitch may differ each time, so it does not sound the same twice |
| Volume range | The lowest and highest gain variation in dB |
| Sound kind | Gun, footstep, speech, loop, door, impact, ambience, music or UI. Reads a sound of that kind from the open level for its class, distances, sample rate, channels and codec |
| Label takes | Saves marked stretches as consecutive takes starting at the chosen take |
| Uses | The tags in the open level that refer to the current target |

Studio reports the reference codec with the defaults. The game writer
accepts Xbox ADPCM in mono or stereo. If a reference uses another codec,
choose a writable reference or give the destination format explicitly.

Distances are in world units, with metres beside them. A field left alone
keeps what the sound has.

**From** is a distance. Play in the editor turns the sound down as the game
does at that distance. **Hear it in the game** plays it from a point that far
in front of the player.

The game has a saved sound only in a level its package was built on. A save
puts its package in front, and **Play** builds that in
([With the package](../editor-play.md#with-the-package)). **Start the level
with it** does so for this sound's package, whichever is in front
(`package.play`). A sound that has changed is saved and played again, and the
pane says so. The game Studio starts is silent until **Game audio** is on, in
the Game menu or with **Turn on** beside Play once a sound is saved.

### Taking out

What was added to a sound can be taken out of it, in the package. The tracks
on the screen stay open and go nowhere. It is one step of theirs, named for
what went (**Undo Take out take 3**).

| Button | Takes out | Is there for |
|---|---|---|
| **Take this take out** | the take, and the same take of a loop's start and end when they have as many (`App::mix_take_out`) | a take past the ones the sound came with. The first of a new sound stays |
| **Take this track out** | the track with its alternate (`App::mix_loop_out`) | a track the package added, but for the only one |
| **Take the alternate out** | the alternate with its way out | any alternate |
| **Take it out** | the way out, or the sound heard now and then | either |

The takes or tracks after it are called one less, in their files, in their
documents and in the tabs that are open. The document of what was taken out is
kept beside the others as `out-<its name>.mix.yaml` (`app/mixes/take_out.rs`).
A sound that a track played stays a sound of the package.

| Undo of it | How |
|---|---|
| puts the files back as they were, to the byte: the sounds, their settings, the documents, the looping sound and the mouths | it reverts the changes that taking out made in the package's journal, the last first, all or none ([the journal](../../../tools/workspace/package-journal.md#how-it-works), `App::changes_revert`) |
| gives every open tab of the package its number again, at every step, and what it went into to one that went nowhere | `take_out::Gone`, `Project::taken` |
| is refused, and changes nothing, when one of those files was written since, by a save or another taking out | the reason names the change that wrote it, or the file |

Redo takes it out again the same way. The step is of the tab it was asked in
and goes with that tab. The journal keeps the changes, and
**Changes** can revert them later.

## Saves

| Into the package | Is |
|---|---|
| `sources/sounds/<name>/<name>-<take>.mix.yaml` | The tracks, with every change |
| `sources/sounds/<name>/<name>-<take>.mix/` | The files they are made from |
| `sources/sounds/<name>/<name>-<take>.wav` | The finished take, as the build reads it |

A looping sound's parts are each saved so, as the finished takes of their own
sounds, and its tracks are in `sources/music/<path>/track<n>-<take>.mix.yaml`,
with `-alternate` or `-way-out` after the track for those, and
`detail<n>-<take>.mix.yaml` for one that is heard now and then. A new looping
sound's parts are new sounds, and its own tag is `sounds/<name>.lsnd.yaml`.

A take of a pitch range past the first is `<name>-pitch<n>-<take>`.

A new sound has the same three in `sounds/`, named after it, and
`<name>-<take>` for each take past its first. Its first take says what kind it
is and how it is heard: another take adds to that, and changes only what it
sets. The saved tracks
open again with the sound. Nothing is saved until **Save**.

## States

| State | Shows |
|---|---|
| Nothing in it | The centred choices bring in a file, choose a game sound, record a take or open a voice. Takes starts empty. The status bar says "No sound yet", and Record names the microphone it listens with |
| A file is being read | "Reading the sound" |
| A change is being worked out | The clip is heard as it was, and the status bar says how many are left |
| Too loud | The finished sound would be cut off at its loudest: how many samples, in the status bar. A press on it evens it out |
| The microphone is on | **Record** is lit, and the status bar says what the next press does |
| No device to play on | The reason, as an error. Everything else works |
| Not saved | A dot on the tab |

## Keyboard

| Key | Does |
|---|---|
| Space | Plays the stretch, or from the playhead, and stops. The playhead goes back to where play began |
| Shift+Space | Stops, and leaves the playhead there |
| L | Repeats the marked part, the stretch or all of it |
| Left, Right | The playhead by a hundredth of a second, or the clips that are picked. With Shift, the edge of the stretch |
| Home, End | The start, the end |
| I, O | The start and the end of the part that repeats |
| Shift+R | Turns the microphone on, then starts a take, then ends it |
| J | Hears the loop's end into its start, or stops |
| ⌘A | Picks all of it |
| ⌘X, ⌘C, ⌘V | Cut, copy, paste at the playhead or over the stretch |
| ⌘D | Copies what is picked after itself |
| ⌘B | Cuts the clips at the playhead |
| Delete, Shift+Delete | Takes it out, and closes the gap or leaves silence |
| K | Keeps only the stretch |
| [ and ] | Fade in, fade out |
| X | Fade across |
| R | Reverse |
| N | Even out |
| S, on a take | Silence where the stretch is |
| V | Shows the volume lines of clips, of tracks, or none |
| G | The picked track's spectrogram, or its waveform again |
| P | A volume point at the playhead: on the picked clip there, or the picked track |
| Delete, the arrows | With volume points picked: takes them away, moves them |
| Up, Down | One dB louder, one quieter |
| ⌥Up, ⌥Down | The picked clips to the track above, or below |
| M, S | Mutes the track, plays it alone |
| T | A new track |
| ⌘I | Import |
| F | Fits the stretch, or all of it |
| Escape | Puts back what is in hand, ends a take, turns the microphone off, stops, or picks nothing |

## Calls

| Call | Command |
|---|---|
| `mix.effect` | Adds, changes, bypasses, moves and names stacks. `catalog` gives starting settings for the additional effects |
| `mix.look` | Selects the page, pencil, zoom, snap, playback speed, frequency scale and Wave/Both/Pitches tracks |
| `mix.compare` | Measures and auditions a stack before or after, with optional loudness matching, or auditions an EQ band |
| `mix.labels` | Lists, edits and exports labels |
| `mix.editing` | Repeats, aligns, joins, converts, edits quiet stretches and samples, and finds zero crossings |
| `mix.generate` | Makes an original signal at the project's rate |
| `mix.record` | Lists input devices, controls an armed capture, chooses and places take parts, and measures or plays a take before and after cleanup |
| `mix.game` | Declares a kind, reads or applies defaults from the open disc, and picks label takes |
| `mix.play` | Auditions an edit, with `game_variation` to draw pitch and loudness from the sound's game settings |

Editing calls use the document revision and share Undo with the Sound
screen. The audio and export calls report their results independently of
Undo. Read the [agent API](../../../tools/sound-edit/sound-editor.md#the-agent-api)
for the shared frame and selection conventions.

## Not here

Rehearse all the tracks and edit their flags and fades in the
[Music view](../rich-editors.md#music-looping-sounds). The mouth that goes with a line is made again when the take is saved, and drawn by
hand on [Lips](../lips.md), beside the sound's wave.
