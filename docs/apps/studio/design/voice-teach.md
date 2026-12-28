# Teaching a voice

Status: Partly built. The page, the calls, the crate and the process are written; the page has not been captured, and no voice has been taught through Studio.
Code: `crates/apps/studio/src/ui/screens/voice/teach.rs` (`Teach`), `app/voice_teach.rs` (`App::voice_board`, `voice_teach_start`), `api/voice_teach.rs`, `voice/f5.rs` (`F5`), `crates/tools/voice-teach`, `crates/platform/voice-f5`. Tests: beside them, and `api/voice_teach/tests.rs`.
Switch: none.

```text
 [Lines | Set up | Teach]   play stop                       [Search her lines] [which]
 (v) 14 minutes 20 seconds ready                                      [Teach Cortana]
     ==============================================
     Needs 10 minutes. 163 of 198 lines are ticked.
     Line          Sound      Length  Words                       Left out because
 v Learns from these   163 lines, 14 minutes 20 seconds
 [x] > a line      ~~~~~       4.4 s  ...
 v Left out   35 lines. Tick one to use it all the same
 [ ] > a line      ~~~         1.1 s  ...                         ! Loud noise behind it

 while it learns, and after:
 (o) Cortana is learning, step 430 of 600                                       [Stop]
 >  A real line  ~~~~~~~  its words                    4.4 s  [x] Play it before each one
 She says  the same three   Before     Step 200     Step 400 newest   Step 600
 Hold on, Chief. ...        > ~~~~     > ~~~~       > ~~~~            not there yet
 Which one of them ...      > ~~~~     > ~~~~       > ~~~~
 Get down! Get down now!    > ~~~~     > ~~~~       > ~~~~
 Pick the one that sounds most like her             [Use this voice]
```

The third pane of a voice. It learns from its own lines, says the same three
lines along the way, and a person picks the point that sounds right. All of it
stays on the computer it is done on.

## The path

| Step | What happens |
|---|---|
| Set up | Finds the voice's lines and writes down what they say ([voice.md](voice.md)) |
| Fetch | The voice every other starts from: F5-TTS v1 Base, 701 MB, once, CC BY-NC 4.0. Three files, each checked against its SHA-256; a half that was fetched is gone on with |
| Choose | Each line is judged and ticked, or left out with the reason. A tick goes over the judgement |
| Teach | `voice-f5 teach` learns from the ticked lines, after everything else on the machine |
| Hear | Before the first step, every so many steps, and at the end, it says the three lines |
| Use this voice | The point is copied to `kept`, and new lines are said with it under Lines |

**Teach** is off, with why, until ten minutes are ticked, every line was
listened to, the program is beside Studio and nothing else runs.

## Which lines are left out

`voice_teach::judge`, over the words, the length, the loudness and what was
measured of the sound (`measure`): the pitch of each 40 ms, and how quiet it is
between the words.

| Reason | When | A tick can go over it |
|---|---|---|
| Nobody wrote down the words | There is no text yet | no |
| Nothing to hear in it | It was listened to, and no words were heard | no |
| The words do not fit its length | Over 25 letters a second, or under 1.5 in a line of 2.5 s or more | yes |
| Two people talk | A dash or a name starts another speaker in its words, or 35% of its pitch is another person's | yes |
| Sounds like somebody else | 80% is | yes |
| Much louder than the rest | 8 LU over the voice's middle loudness | yes |
| Loud noise behind it | Less than 14 dB between the speech and its rests | yes |

These are measures, not a listener: a quiet explosion or a second person of
the same pitch gets through, and a voice that shouts all the time is not
"louder than the rest". The ticks are for what they miss.

## How long

| | |
|---|---|
| Steps | 400 for up to 400 lines, else 600, or a number from 50 to 5,000 |
| Hear it every | 200 steps, or 50 to 1,000 |
| Time left | From the steps done since this start and the time they took. Nothing is said before there is a pace |
| Stop | The process is ended. It goes on from the last ten steps, with the lines and the numbers it was begun with |
| Start again, Teach it again | From nothing, with what is ticked. What was not kept goes |

## What is kept, and where

```text
<data root>/voices/<voice>/
  teach.json                  the ticks, the three lines, the numbers
  model/train.jsonl           the lines it learns from
  model/run.json, say.txt     what it was asked for
  model/run.part/, run/       the teaching that runs or stopped, and one that is done
    points/00200/             three takes, and what was learnt by then
  model/kept/<begun>-00600/   a point that was kept: about 2 MB
  model/trained.json          the one that says the voice's lines
```

A kept one is used, or removed, at the right under **Kept on this Mac**.
Removing the one in use puts the voice back to copying one of its lines.

**It stays here.** A voice that learnt from the disc goes in no package, no
publish and no upload: weights are refused by the name of the file and by what
is in it (`workspace::h2pkg::model_weights`), so another name does not help.
The lines it says are new and may go in a package, marked as made.

## Processes

| Process | When | Ends |
|---|---|---|
| `voice-f5 teach` | While it learns | When it is done or stopped. Its files are written whole, so it can be ended anywhere |
| `voice-f5 serve` | From the first new line | With Studio, before a teaching starts, or by itself when nothing is asked |

Both run at the lowest priority (`host_shell::process::idle`). `voice-f5` is
looked for beside Studio's own program; there is no other place and no switch.
`cargo build --release -p voice-f5 --no-default-features --features metal`
makes the one for a Mac ([its README](../../../../crates/platform/voice-f5/README.md)).

## When it cannot

| | What the page says |
|---|---|
| No program beside Studio | "No voice that runs on this Mac can say new lines yet" |
| Nothing fetched | "This Mac needs a voice to start from", its size and terms, and **Fetch it** |
| No lines | "It has no lines yet", and **Go to Set up** |
| Too few minutes | **Teach** is off: how much is ticked, and what it needs |
| It failed | The program's own sentence, under the bar. **Go on** tries from where it was |
| The announcer | "There is nothing to teach this voice": Fish Audio says its lines |

## Keys

| Key | |
|---|---|
| 3 | This pane |
| Up, Down | The line, or which of the three |
| Left, Right | The point before, the point after |
| Space, C | Play it; play it after the real line |
| Return | Tick the line, or leave it out |
| Command Z | Takes back a tick, a line it says or a number |

## Calls

| The page | The call |
|---|---|
| All of it | `voice.teach.state` (`lines` for the table) |
| A tick, the three lines, the numbers | `voice.teach.set` |
| Fetch it, Teach, Go on, Start again, Stop | `voice.teach.fetch`, `.start`, `.stop` |
| Use this voice, one that was kept, Remove | `voice.teach.keep`, `.remove` |
| The points, and a press on one | `voice.samples`, `voice.samples.play` |

## Not verified

- How well the measures find a second speaker or noise in the game's own lines.
- How long a teaching takes beside a running game.
