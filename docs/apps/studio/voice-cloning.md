# Voice cloning: new lines in a game character's voice

Status: Partly built. The dataset builder, the jobs, the provider, the API and the sound editor's New line (setup chain, Chat-written variants, takes, Keep) are built and tested on invented maps and a fake sidecar; the Python sidecar, the tag-path rules and the subtitle pairing are not yet run against a disc.
Code: `crates/apps/studio/src/voice/dataset.rs` (`build`), `voice/clone.rs` (`CloneVoice`), `voice/sidecar.rs` (`Managed`, `Process`), `crates/apps/studio/sidecar/voice_clone.py`, `app/voices.rs` (`AppLines`, the jobs), `app/announcer.rs` (`App::voice_say` with `Engine::Clone`), `app/voice_batch.rs` (the batch), `app/new_line.rs` (new lines), `api/voice_clone.rs`, `api/voice_newline.rs`, `ui/voices/new_line.rs`, `ui/voices/training.rs` (the training view), `ui/voices.rs` and `ui/voices/{setup,lines}.rs` (the voice document). Tests: `voice/dataset/tests.rs`, `voice/tests.rs`, `ui/voices/training.rs`, `api/voice_clone/tests.rs`, `api/voice_newline/tests.rs`, `app/new_line.rs`.
Switch: none.

Studio makes new dialogue in the voice of a game character (Master Chief,
the Arbiter, Cortana, Sergeant Johnson, the multiplayer announcer and the
rest) so mod makers can add lines in the original voices. The clone learns
from that character's own lines on the user's disc, paired with their text.
The rule that must hold: disc audio, the datasets built from it and the
model weights stay on the user's machine. Nothing is uploaded, nothing is
committed, and the model runs locally with the network off.

## How it works

1. **The dataset** (`voice.dataset.build`). `dataset::build` reads every map
   of the open source through `AppLines`, which browses each map in the
   Tags tool and decodes its sounds with the Sound tool's decoder
   (`App::sound_tags`, `sound_info`, `sound_clip`; ADPCM and the codec
   streams, [rich-editors.md](rich-editors.md)). It keeps the `snd!` tags
   under `sound\dialog\` that the character's rules pick, each tag once
   across maps, and every permutation of the first pitch range.
2. **Cleaning.** Each permutation is made mono, trimmed of silence
   (-50 dBFS, 40 ms kept at the start and 80 ms at the end), and dropped
   when it is shorter than 1 s or longer than 15 s, silent, has more than
   0.1% of its samples at full scale, or is radio-filtered. A clip is
   radio-filtered when less than 1% of its energy is under 250 Hz and less
   than 0.4% is over 4 kHz (`dataset::analyse`, `Filter::radio`), or when a
   folder of its path has `radio` in it. The class byte is kept in the
   manifest but not used: its values are not interpreted yet
   ([sound.md](../../formats/tags/sound.md)). The kept clip is low-passed and
   resampled to 24 kHz mono 16-bit (`dataset::resample`), the rate F5-TTS
   takes.
3. **Text.** A sound with one permutation takes the subtitle whose string
   id name is the tag's last path part (`dataset::subtitles_of`, every
   `unic` tag's English entries, cleaned by `clean_text`: stage directions
   in brackets and a leading `Speaker:` taken off). The rest (combat
   chatter, the announcer, sounds with several takes) are marked `pending`
   and transcribed by the local Whisper in a background job; a clip it
   hears nothing in is `none` and never used.
4. **The manifest.** `<data root>/voices/<character>/manifest.jsonl`, one
   line per clip: `id`, `path`, `text`, `text_from` (`subtitle`, `asr`,
   `pending`, `none`), `duration_ms`, `source_tag`, `map`, `permutation`,
   `class`, the source's `lufs` and `peak_dbfs` (trimmed, before
   resampling), and the two band shares. `dataset.json` beside it records
   the rules, the filter and what was dropped and why. A rebuild replaces
   the clips and keeps the Whisper's transcripts of clips with the same id.
5. **The model** runs in a Python sidecar Studio installs on first use
   (below). `voice.clone.say` picks a reference line from the dataset (the
   one named, else a subtitled line of 3 to 10 s nearest 7 s), and the
   model says the new text in that line's voice and delivery, with the
   character's fine-tuned weights when there are some.
6. **The line** then goes the way a Fish Audio line goes
   ([announcer.md](announcer.md), "A line, step by step"): cached by
   request (the backend and the fine-tune's digest are in the key), brought
   to 44.1 kHz, trimmed, brought with one gain to the median loudness of the
   character's own lines (`App::character_target`, the dataset's `lufs`,
   measured by `sound.measure`'s meter), saved under
   `<data root>/voices/<character>/lines` (or `clips/<clip>.wav`), and
   played. `voice.commit` keeps a clip as it does a Fish line: a `sound` item of
   the edit target with `tag`, or a file in the checkout with `clip`.

### Naming a character

`dataset::CHARACTERS` gives each character an id, a name and three kinds of
rule, matched against the lowercase tag path: path prefixes (the announcer:
`sound\dialog\multiplayer\`), folder names under `sound\dialog\`, and
speaker codes, the letters after the last `_` of the tag's last part (a
trailing number allowed). The folders and codes in the table are our guess
at the disc's naming (**S**). `voice.characters` lists the codes and folders
the maps really have, with counts and a sample tag, so the table can be put
right from the first run; until then `voice.dataset.build` takes `paths`
(pieces of tag paths) and a new character id for any speaker.

### Pairing a line with its text

The subtitle a cutscene or mission line shows is believed to be a `unic`
entry whose string id name is the sound's tag name (**S**). A stronger link
is the scenario's scripts, which start a sound and show a subtitle next to
each other; that is not read here. Lines with several takes do not take a
subtitle, since one name captions them all; they go to the Whisper.

### The sidecar

`voice::sidecar` writes the built-in script and the backend's
requirements into `<caches>/voice-clone/<backend>/`, makes a venv there
(uv's Python 3.12 when `uv` is installed, else `python3 -m venv`), installs
the requirements, and runs the script's `prepare` op, which downloads the
model's and the Whisper's weights into `<caches>/voice-clone/hf`
(`HF_HOME`). `installed.json` holds a digest of the script and the
requirements; a Studio with another script installs again. Every other run
sets `HF_HUB_OFFLINE=1` and `python -I`. The protocol is JSON lines on
stdin and stdout (`voice/sidecar.rs` header); stderr is
`sidecar.log`. The install, the transcription and the fine-tune run as
background jobs, one at a time (`app::voices::Voices::start`);
`voice.dataset.status` and the voice document's Setup pane show their stage, progress
and last log lines.

`f5-tts-mlx` 0.2.6 draws its noise as `mx.random.normal((channels, dur))`
with `dur` an element of a float32 `mx.array` of durations, which current
MLX refuses as a shape (`TypeError: normal(): incompatible function
arguments ... Invoked with types: tuple`). The script's
`whole_number_shapes` wraps `mx.random.normal` so every shape is made of
Python ints; `say` and `train` call it. The sidecar's tests are
`crates/apps/studio/sidecar/test_voice_clone.py` (a fake `mlx.core`; run
`python3 -I` on the file).

### The models

| Backend | What | Runs on | Clone | Fine-tune | Licence |
|---|---|---|---|---|---|
| `f5-mlx` (default) | F5-TTS through `f5-tts-mlx` | MLX, Apple Silicon | from a 24 kHz reference of about 5 to 10 s | yes, MLX | code MIT; weights as F5-TTS's base, CC-BY-NC-4.0 (**S**: check the model card) |
| `qwen3-tts` | Qwen3-TTS 1.7B Base through `qwen-tts` | PyTorch, MPS (**S**) | from a 3 s or longer reference | not here | Apache-2.0 |

**Design.** F5-TTS is the default because its MLX port runs natively on a
Mac, clones well from one short clean reference, and has an MLX training
path (`f5_tts_mlx.trainer`), so the fine-tune on 20 to 60 minutes of one
speaker stays on the Mac. Qwen3-TTS has open weights under a looser
licence and a voice-clone API (`Qwen3TTSModel.generate_voice_clone`), but
its examples are CUDA-first and its fine-tune is PyTorch; it is the
switchable second backend (`backend` on `voice.clone.say`). GPT-SoVITS
clones well from minutes of speech but is a PyTorch web-UI project with
its own training flow; it is not wired in.

### The fine-tune

`voice.clone.train` writes the lines with text to `model/train.jsonl` and
starts the sidecar's `train`: the pretrained model, AdamW at 1e-5, the
flow-matching loss of `model(mel_spec, text=, lens=)` as
`f5_tts_mlx.trainer` computes it, gradients clipped at 1, one clip a step
(default `max(2000, 4 × lines)` steps). The trainable parameters are saved
to `model/model.safetensors` and recorded in `model/trained.json`; `say`
loads them over the base model. It needs 10 minutes of speech with text
(`MIN_TRAIN_MINUTES`) unless `min_minutes` says otherwise; a small dataset
(the announcer's lines come to a few minutes) can give an unstable voice.

In a voice's Setup pane the dataset's minutes are shown, and while they are
under 10 the button reads "Train anyway" and a "Least minutes" field
(default 10, 0 or more) is the `min_minutes` it sends. The "Model" picker
beside it chooses the backend that says and trains. `qwen3-tts` clones
from a reference line with no fine-tune: a character with a dataset
whose lines have text (the build transcribes the rest) is cloned by
"Say it" with no training, from a dataset clip (default: the subtitled
line nearest 7 s, else the longest line with text up to 12 s).

## Interfaces

- Agent API: `voice.characters`, `voice.dataset.build`,
  `voice.dataset.status`, `voice.clone.train`, `voice.clone.say`
  ([agent-api.md](agent-api/agent-api.md), "Voices").
- Agent API: new lines, `voice.newline.*` (agent-api-media.md, "New lines").
- Agent API: the batch, `voice.say_batch`, `voice.batch.status`,
  `voice.batch.run`, `voice.batch.save` (agent-api.md, "Voices").
- The voice document (`Doc::Voice`; a row of the Browser's **Voices** kind
  or of the command bar): the announcer's Fish Audio voice says one line;
  a character's clone says a batch, in the flow below. The dataset, the
  fine-tune and the model's jobs are its **Setup** pane. **New line** in a
  sound's **Lines** pane (`ui/voices/new_line.rs`) starts a draft
  (`App::new_line_start`, above) for the voice its path maps to
  ([studio-flow.md](studio-flow.md), "Voices and the announcer"). A batch row
  that targets the sound (`App::sound_new_line`, `voice.say_batch`'s `tag`)
  still shows in the pane.
- `voice::sidecar::Launcher` and `Sidecar` are the seam the tests replace
  (`voice::fake::FakeLauncher`); `voice::dataset::LineSource` the one the
  dataset builder reads through (`voice::fake::FakeLines`).

## New lines

A **new line** is the whole job of "give this character a line the disc
does not have", from the sound editor's **Lines** pane (a dialogue
sound, or a character's voice) or from the Chat
([agent-api-media.md](agent-api/agent-api-media.md), "New lines").

```text
 Lines pane                      draft (app/new_line.rs)
┌───────────────────────────┐
│ Voice [Cortana         v] │   pick from every character, each with its
│                           │   state: not trained | training | ready
│ ┌ training view ────────┐ │   while a setup runs (below): the line
│ │ (✓)──(✓)──(3)──( 4 )  │ │   editor waits under it
│ │ Voice ready + Play    │ │   a ready chain's first line in the voice
│ └───────────────────────┘ │
│ New line [ Hold on...   ] │
│ [Generate] [Write w Chat] │-> 3 takes / Chat (Rush session) ->
│ Scene [ the hangar ...  ] │   voice.newline.offer variants
│  ( ) Hangar's hot, Chief. │   click one to say it
│  Take 1 ▁▃▇▅▂  Play Keep  │   waveform, Play, Keep, Again
└───────────────────────────┘
 Keep -> sound item (new tag) + subtitle in dialogue/new-lines.json
         of the edit target package
```

1. **The voice.** The picker lists every character with its state
   (`App::new_line_voices`): `ready` is a fine-tuned voice (or a backend
   that clones from a reference alone, `qwen3-tts`, with its dataset);
   `training` is a setup running; `not trained` is the rest. A voice with
   a dataset and no fine-tune can still say a line; the picker says it is
   not fine-tuned.
2. **Setup, once per voice** (`App::new_line_setup`, `voice.newline.setup`,
   the pane's **Train <name>'s voice**): one chain over the jobs above,
   one step per frame: (1) the dataset from the open disc, (2) the
   Whisper's text for the clips with none, (3) the local model's
   install, (4) the fine-tune (`new_line::STEPS` names them). It draws
   as the training view below. A step that was already done (a built
   dataset, an installed model, a fine-tune) is passed at once. A
   failure stops the chain with why and **Try again** starts it from the
   top; the fine-tune's refusal for too little speech (under 10 minutes)
   is one such stop, and `min_minutes` lowers it. Step 1 is a job too
   (`App::start_dataset`): every map of the source is read on its thread
   (`MapLines`: each map opened from its file, its sounds decoded there),
   never through the Tags tool, so the window draws on and the Tags list
   keeps its map and selection; its progress is the maps read of all and
   the clips kept. With no source (a lone open scenario) it reads on the
   UI thread as `voice.dataset.build` does (`AppLines`, which puts the
   browsed map back as it was, its selected tag with it). **Cancel**
   (`App::new_line_cancel`, `voice.newline.cancel`) stops the dataset
   build before its next map (its half-built manifest is removed), a
   transcription before its next batch and a fine-tune at once (its
   sidecar is killed, `Sidecar::stopper`); the shared model's install
   runs on to its end. A chain that did work ends by saying a first line
   in the new voice (`Setup::sample`: another of its dataset lines, from
   the clone's reference clip). The chain needs the disc open for step
   1. Everything runs on this Mac. The API's `detail` and `setup.line`
   keep the one-line form, `Step 2 of 4: writing out the text of the
   clips 12 of 40`.
3. **The line.** Typed, or written by the Chat: **Write with Chat**
   (`voice.newline.write`) sends one message into the Chat's Rush session
   (`rush session send`) with the character's name, the scene the user
   typed and the sound's tag path, and asks it to answer with
   `voice.newline.offer`. **No dataset line, subtitle or audio is in that
   message**: the disc's text and sound stay on the machine (the owner's
   rule). The variants are listed in the pane; clicking one makes it the
   text.
4. **Takes.** **Generate** (`voice.newline.generate`) queues three takes of
   the text with the clone, each from another reference line of the
   dataset (`new_line::references`: the clone's own pick, then the next
   nearest to 7 s) at pace 1.0, 0.94 and 1.06, so the three differ in
   delivery. Each is a line as `voice.clone.say` makes it (cached,
   trimmed, brought to the character's loudness, never played). A take
   that fails fails alone. The pane draws each waveform; **Play** is the
   audition, **Again** asks the model again, not the cache.
5. **Keep** (`voice.newline.keep`, the pane's **Keep**) writes into the
   edit target package (the picker opens when there is none, and the Keep
   goes on once one is chosen): a `sound` item with a new tag beside the
   sound the line started from (`new_line::new_tag`:
   `<folder>\<character>_new_<first words>_<4 hex of the text>`, or
   `sound\dialog\<character>`), as `voice.batch.save` writes one; and
   the line's subtitle (default the text said) as an entry
   `{tag, character, text, subtitle, beside}` of the package's data item
   `dialogue/new-lines.json`. Keeping again updates both. The cloned line
   ships in the package like any sound; the dataset and weights never
   enter it (`check_committable`).
6. **A batch** (`voice.newline.batch`): lines pasted or a CSV
   (`new_line::parse_csv`) become one draft each with its takes.

The subtitle record is data: no build reads it yet, so the game does not
show the subtitle (see Not verified).

### The training view

`ui/voices/training.rs` draws a voice's setup inline in the New line
pane, on a card washed in the chain's state colour (accent running,
green ready, amber stopped).

```text
┌──────────────────────────────────────────────────────────┐
│  (✓)━━━━━━━━━(✓)━━━━━━━━━( 3 )─────────( 4 )              │ stepper
│  Dataset     Transcribe   Model        Fine-tune         │
│  done before 4 min        12 s                           │ took / running for
│                                                          │
│  Teaching the model Cortana's voice           [Cancel]   │ headline
│  Learning from 412 of Cortana's lines, a pass each epoch │ status
│  ██████████████▓▓▓▓░░░░░░░░░░░░░░░░░░░░░░░░░░░   32 %    │ eased bar
│  [640 / 2,000] [2 of 5] [3.2 steps/s] [7 min]            │ step epoch rate left
│  loss 0.412  down 38 % from the first steps              │
│  ╲___                                    ·               │ the curve grows
│      ‾‾╲____.●                                           │ across the steps
└──────────────────────────────────────────────────────────┘
```

| Step | Headline and status | Feed |
|---|---|---|
| Dataset | Gathering `<name>`'s lines; `n of m maps read · clips found · ETA` | the maps as they are read (`reading <map>`) |
| Transcribe | Listening to `<name>`'s clips; `n of m clips written out · rate · ETA` | each clip as the Whisper writes it out, newest on top: its envelope, its length, its text typing in (`heard nothing: left out` for an empty one) |
| Model | Preparing the voice model; the install stage, one time, shared by every voice | the install's last three lines |
| Fine-tune | Teaching the model `<name>`'s voice; the lines it learns from | tiles for step, epoch (`step / lines + 1`), rate and time left, and the loss curve: x the step over all steps, the area under it washed, the newest point pulsing once |
| Ready | `<name>`'s voice is ready; the lines, minutes and steps it was tuned on, and how long the chain took | a burst as it lands, then the first line: **Play**, its waveform, its words |
| Failed, cancelled | Training stopped at `<step>` (why, from `voice::readable`) or Training cancelled | **Try again** or **Start again** |

Every number is a job event: the job's `Progress`, and its `Feed`
(`app/voices.rs`): the clips a transcription wrote out (`JobCtl::heard`,
after each batch of 16, with the clip's envelope read from its WAV), the
fine-tune's mean loss parsed from the sidecar's `loss 0.4123` progress
text (`loss_of`, `JobCtl::loss`) and the lines per epoch, the clips a dataset
build has kept (`JobCtl::found`, its `LineSource::reading` each map), and the first
count of the stage, which the rate and ETA run from (none for two
seconds). A batch of clips lands at once, so each shows 90 ms after the
one before (at most 1.5 s late). The job's `voice.dataset.status` entry
carries the last `loss` and the `epoch`.

The view moves only while something settles: the bar easing 350 ms to a
new count, a clip's text typing (60 characters a second, at most 1.2 s),
the newest clip's wash, a new loss point's pulse (600 ms) and the ready
burst (1.4 s). Each asks `perf::keep_drawing` for that long; between
events the editor idles at its tick, so a fine-tune with no new step
draws nothing.


## The batch

`app/voice_batch.rs` holds the rows the voice document and the API share. A row
is a line, its voice (its own, else the batch's), an output name (a clip
id) and optionally the `snd!` tag it replaces. Rows are added one at a
time, pasted (one per line; `name<Tab>text` names a row) or imported from a
text file of at most 1 MB.

**Say all** (`Batch::queue`) fails a row with
a problem at once (no text, no voice, a bad or repeated output name) and
queues the rest; `App::poll_voice_batch` then moves one step per call: a
queued row becomes `running`, the next call says it with
`App::voice_say` and `Engine::Clone` (not played), so each row is cached,
trimmed and levelled as `voice.clone.say` does it. The window calls it once
a frame; `voice.say_batch {wait}` runs it to the end. A row that fails
(for example, the model not installed yet, whose install starts) fails
alone with why, and **Say all** asks the failed rows again. **Re-run**
asks the model again instead of the cache.

**Save** in the document header (`App::voice_batch_save`) writes completed
lines as `sound` items in the edit target. Each item's identity is its target sound or clip
name. A tag names a sound as a whole, including every permutation.

In **Lines**, select a row's **Standalone clip** or **Replaces** field
(`ui/voices/targets.rs`). The picker lists every dialogue sound in the
shown map. Scroll through the list or search by name or path. The picker
opens at the current replacement and marks it with a check.

The refresh button reads the map again. Searching, refreshing and changing
maps leave the row's choice intact. Choose **Standalone clip** to clear it.

The voice document requires an output name or a game line to replace
(`Batch::blocked`). Until the row has one, **Say** and **Say all** are off
and the row explains why. A row's failure is shown as a sentence
(`voice::readable`): a known library failure says what to do, a Python
traceback is cut to its last line, and the whole text stays in the API's
`why` and in `sidecar.log`.

## Rules and limits

- Everything is written under `<data root>/voices/` or the caches dir,
  never in a checkout. `voice.commit` is the only step that copies a line
  into a package or a checkout, and only a line the user asked for. It
  refuses a path inside a `dataset` or `model` folder.
- No audio, transcript or weight is sent anywhere. The only network the
  clone uses is the install's package and weight downloads.
- One background job at a time; a build or a train while one runs is
  `REFUSED`. A line asked for before the model is installed starts the
  install and is `REFUSED` with `step: install`.
- Sounds whose decode needs the game's executable need it here too
  ([rich-editors.md](rich-editors.md)).
- The window reads the character's manifest every frame it is open.

## Evidence

- The filters, the resampler, the manifest, the reference pick and the
  build over invented maps: **Test** `voice/dataset/tests.rs`.
- New lines: the setup chain end to end, the Chat's request and answer, three takes, Keep with its subtitle record, the CSV batch: **Test** `api/voice_newline/tests.rs` (fake sidecar and fake Chat); the tag and CSV rules: **Test** `app/new_line.rs`.
- The jobs, the install on first use, the clone's line and loudness, the
  fine-tune record: **Test** `api/voice_clone/tests.rs` (fake sidecar).
- The sidecar protocol and the install stamp: **Test** `voice/tests.rs`
  (`the_sidecar_protocol_reads_progress_and_the_answer`,
  `the_sidecar_is_installed_only_by_a_matching_stamp`).
- The `f5-tts-mlx` and `qwen-tts` calls follow their repositories'
  examples and sources (**S** until run).

## Not verified

- New lines on a real disc: the setup chain's four steps in a row, the three takes' sound, the Chat's reply through a real Rush session.
- That the game shows a kept line's subtitle: nothing reads `dialogue/new-lines.json` yet, and a `strings` override can only change a string the map has.
- The folders and speaker codes of `CHARACTERS` against a disc.
- That subtitle string ids are named as their sounds, and how many lines
  pair that way.
- The radio thresholds on real radio and intercom lines, and Cortana's
  effected voice.
- The sidecar's install, `say`, `transcribe` and `train` on a Mac, and how
  long each takes.
- Qwen3-TTS on MPS.
- How a clone line sounds against the character's own lines.

## Related

- [announcer.md](announcer.md): the line pipeline the clone shares.
- [agent-api.md](agent-api/agent-api.md), "Voices".
- [tag-workspace.md](../../tools/workspace/tag-workspace.md): the tags extracted from the disc.
- [sound.md](../../formats/tags/sound.md): the `snd!` header and its class byte.
