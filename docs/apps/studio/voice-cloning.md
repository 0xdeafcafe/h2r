# Voice cloning: new lines in a game character's voice

Status: Partly built. The dataset builder, the jobs, the provider, the API and the Voice screen (setup steps, variants the assistant writes, takes, Keep) are built and tested on invented maps and a fake sidecar; the whisper.cpp sidecar, the tag-path rules and the subtitle pairing are not yet run against a disc.
Code: `crates/apps/studio/src/voice/dataset.rs` (`build`), `voice/clone.rs` (`CloneVoice`), `voice/sidecar.rs` (`Managed`, `Whisper`), `app/voices.rs` (`AppLines`, the jobs), `app/announcer.rs` (`App::voice_say` with `Engine::Clone`), `app/voice_batch.rs` (the batch), `app/new_line.rs` (new lines), `api/voice_clone.rs`, `api/voice_newline.rs`, `api/voice_screen.rs`, `voice/maker.rs` (`Maker`), `ui/screens/voice/` (the [Voice screen](design/voice.md)). Tests: `voice/dataset/tests.rs`, `voice/tests.rs`, `api/voice_screen/tests.rs`, `api/voice_clone/tests.rs`, `api/voice_newline/tests.rs`, `app/new_line.rs`.
Switch: `H2_WHISPER_CLI`.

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
5. **The model** is meant to run in a sidecar Studio installs on first use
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
   the edit target, or with `clip` and `repo` a file in the checkout.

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

There is no Python. `voice::sidecar::Managed` runs speech to text with
[whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s `whisper-cli`,
one process per clip: Studio resamples the 24 kHz clip to a 16 kHz WAV in
`<caches>/voice-clone/whisper/scratch`, runs
`whisper-cli --model … --file … --language … --no-timestamps --no-prints`
and takes its text. The install (the
screen's **Write them down**, or the first request that needs it) checks for `whisper-cli` (`brew install whisper-cpp`;
`H2_WHISPER_CLI` names another) and downloads the model once with `curl`,
`ggml-large-v3-turbo-q5_0.bin` from the whisper.cpp model repository, into
`<caches>/voice-clone/whisper/`; `installed.json` holds a digest of the
model's name and URL. A transcription never touches the network. The ops
are the `Sidecar` trait's (`hello`, `prepare`, `transcribe`, `say`,
`train`); the install, the transcription and the dataset build run as
background jobs, one at a time (`app::voices::Voices::start`);
`voice.dataset.status` shows their stage, progress and last log lines, and
the Voice screen's Set up how far the step is.

**Not available: saying and training.** `say` and `train` refuse with
"No voice that runs on this Mac can say new lines yet"
(`sidecar::no_model`). F5-TTS (`f5-tts-mlx`) and Qwen3-TTS are Python libraries with no
Rust or C++ port Studio can run, so cloning a line and the fine-tune wait
for one. The datasets, the jobs, the provider, the API and the setup
chain still run, over the fake sidecar in tests (`voice/fake.rs`).

### The models

| Backend | What | Clone | Fine-tune | Licence |
|---|---|---|---|---|
| `f5-mlx` (default) | F5-TTS | refused (no non-Python model) | refused | code MIT; weights as F5-TTS's base, CC-BY-NC-4.0 (**S**: check the model card) |
| `qwen3-tts` | Qwen3-TTS 1.7B Base | refused (no non-Python model) | not planned | Apache-2.0 |

**Design.** The backends are what a future model plugs into
(`voice::sidecar::Backend`, `backend` on `voice.clone.say`). F5-TTS stays
the default because its MLX port clones well from one short clean
reference and has a training path, so the fine-tune on 20 to 60 minutes of
one speaker could stay on the Mac. GPT-SoVITS is a PyTorch project and is
not wired in.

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

Set up shows the minutes there are and keeps **Teach it** off while they are
under 10; `min_minutes` and `backend` are the calls' alone. `qwen3-tts` clones
from a reference line with no fine-tune: a character with a dataset
whose lines have text (the build transcribes the rest) is cloned by
**Say it** with no training, from a dataset clip (default: the subtitled
line nearest 7 s, else the longest line with text up to 12 s).

## Inventory

The inventory says what the sources hold for voice datasets before any is
built, read only: `voice.inventory`. It reads what the dataset builder
reads and runs the builder's own cleaning (`dataset::clean`) and pairing,
without writing a clip.

```text
open disc's maps ──┐                       ┌─ by game ─ alignment, coverage, drops
                   ├─ voice::inventory ────┼─ by map
level store:       │   ::survey            ├─ by character
 halo1/, halo3/  ──┘   (clean + pair)      └─ rows: clips, ambiguous, unmatched
datasets' manifests ── ASR marking (read only)
```

| Part | Where |
|---|---|
| The pure survey and report | `voice/inventory.rs` (`survey`, `Inventory::json`, `Inventory::detail`) |
| The read off the UI thread, the store's levels, the game split | `app/voice_inventory.rs` |
| The agent API | `api/voice_inventory.rs` ([agent-api-media.md](agent-api/agent-api-media.md), "Voices") |

**Sources.** The open disc's maps (as `voice.dataset.build` reads them) and
the level store's levels under the tags root (`<tags root>/<game>/`): each
game's `index` gives its dialogue `snd!` rows (main files) by the level
that first gave them, and a stored sound's payload is decoded here (Xbox
ADPCM or PCM). The store keeps no subtitle tables for Halo 1 or Halo 3
levels, so their clips have no subtitle match.

**Game.** The game registry names the games: the host (Halo 2) for the
disc's maps, and each level store game (`halo1`, `halo3`) for its levels
and for a disc map named with its prefix (`halo1_<stem>`). A store tag's
path keeps its key prefix (`halo1\sound\dialog\...`); the rules and the
character see the path under it.

**Character.** The first `CHARACTERS` entry whose rules match, else the
speaker group `voice.characters` shows (`code:<letters>` or
`folder:<first two folders>`), else `other`.

**Text source** of each kept clip: `subtitle` when the builder would pair
it (one permutation, a subtitle of the same lowercased name with text);
else what a dataset's `manifest.jsonl` says of the same clip id: `asr`
(transcribed), `none` (the Whisper heard nothing); else `pending`.

**Matches.** For each tag, against its map's subtitles:

| Kind | Rule | The builder pairs by it |
|---|---|---|
| `exact` | the string id name is the tag's last part, as spelled | yes |
| `normalised` | the same, lowercased | yes |
| `fuzzy` | letters and digits only, `1 - edit distance / longer length` at least 0.8, among subtitles no tag matched exactly or normalised; the best and any within 0.05 of it | no |

A tag with several candidates is **ambiguous**; a subtitle that is the best
candidate of several tags is **contested**. Both are listed with tag paths,
string id names and scores. A subtitle with no candidate is unmatched; so
is a kept clip with none.

**Coverage** is the paired (subtitle) seconds over the usable (kept)
seconds, and the same by count. The cleaning's drops are counted by reason
(`too_short`, `too_long`, `silent`, `clipped`, `radio`, `decode`).

**Read only.** The read runs on its own thread, apart from the voice jobs
(it does not wait for one or hold one up), and stops before its next map when it is
cancelled. It writes nothing: no clip, manifest, summary, transcript or cache
file; the report stays in memory until it is asked again with `refresh`. It
starts no sidecar and no training. The aggregate holds counts, durations,
tag paths, string id names and scores; only `detail {tag, perm}` shows one
clip's own text.

## Interfaces

- Agent API: `voice.characters`, `voice.dataset.build`,
  `voice.dataset.status`, `voice.clone.train`, `voice.clone.say`
  ([agent-api.md](agent-api/agent-api.md), "Voices").
- Agent API: new lines, `voice.newline.*` (agent-api-media.md, "New lines").
- Agent API: `voice.inventory`, the read-only inventory (above; agent-api-media.md, "Voices").
- Agent API: the batch, `voice.say_batch`, `voice.batch.status`,
  `voice.batch.run`, `voice.batch.save` (agent-api.md, "Voices").
- The [Voice screen](design/voice.md) (`Doc::Voice`; a row of the Library's
  **Voices** kind or of the command pane): its lines and takes, and the
  dataset, the transcription and the fine-tune as the steps of **Set up**.
  Its calls are `voice.state`, `voice.read`, `voice.listen`, `voice.lines`,
  `voice.cast.*` and the rest of `api/voice_screen.rs`. **Make a new line**
  under a sound that is speech starts a draft beside it
  (`App::new_line_beside`).
- `voice::maker::Maker` is what the screen and the takes ask: `standing` (can
  it say a line, can it learn, how many minutes it needs, what it learnt),
  `take` and `train`. `CloneVoice` is the one over the sidecar and `Service`
  the one over Fish Audio; `App::voice_maker` picks by the voice
  (`voice_takes::engine_of`). A new local model is another `Maker`.
- `voice::sidecar::Launcher` and `Sidecar` are the seam the tests replace
  (`voice::fake::FakeLauncher`); `voice::dataset::LineSource` the one the
  dataset builder reads through (`voice::fake::FakeLines`).

## New lines

A **new line** is the whole job of "give this character a line the disc
does not have", from the [Voice screen](design/voice.md) or from the assistant
([agent-api-media.md](agent-api/agent-api-media.md), "New lines").

```text
 words + scene          draft (app/new_line.rs)       takes (app/voice_takes.rs)
 typed, or the assistant --> text, how it is said,    --> one at a time on a thread,
 (voice.newline.offer)  what it becomes              each on the voice's list
                                                       |  (voices/<id>/made.json)
                                                       v
                         Keep --> sound item + kind + lips + subtitle + made
```

1. **The setup chain** (`App::new_line_setup`, `voice.newline.setup`) does the
   steps of Set up in one go, one step per frame: (1) the dataset from the
   open disc, (2) the Whisper's text for the clips with none, (3) the local
   model's install, (4) the fine-tune (`new_line::STEPS` names them). A step
   that was already done is passed at once. A failure stops the chain with
   why; the fine-tune's refusal for too little speech (under 10 minutes) is
   one, and `min_minutes` lowers it. Step 1 is a job too
   (`App::start_dataset`): every map of the source is read on its thread
   (`MapLines`: each map opened from its file, its sounds decoded there),
   never through the Tags tool, so the window draws on and the Tags list
   keeps its map and selection. With no source (a lone open scenario) it
   reads on the UI thread as `voice.dataset.build` does (`AppLines`, which
   puts the browsed map back as it was, its selected tag with it).
   `voice.newline.cancel` and `voice.stop` stop the dataset build before its
   next map (its half-built manifest is removed), a transcription before its
   next batch and a fine-tune at once (its sidecar is killed,
   `Sidecar::stopper`); the shared model's install runs on to its end. A
   chain that did work ends by saying a first line in the new voice
   (`Setup::sample`).
2. **The assistant.** `voice.newline.write` sends the assistant one
   message with the character's name, the scene the
   user typed and the sound's tag path, and asks it to answer with
   `voice.newline.offer`. **No dataset line, subtitle or audio is in that
   message**: the disc's text and sound stay on the machine (the owner's
   rule).
3. **Takes.** `voice.newline.generate` queues one to six takes of the text,
   three unless the draft says otherwise (`voice_takes::How`). With no line to
   copy, each is from another reference line of the dataset
   (`new_line::references`: the clone's own pick, then the next nearest to
   7 s) at pace 1.0, 0.94 and 1.06, so they differ in delivery; with one, each
   has another seed. They are said one after another on a worker thread, and a
   frame picks up what is done (`App::poll_new_lines`). Each is cached,
   trimmed and brought to the character's loudness as `voice.clone.say` does
   it, and written on the voice's list (`app/voice_made.rs`). Words that were
   said before get new seeds, so no take replaces another. A take that fails
   fails alone.
4. **Keep** (`voice.newline.keep`) writes into the edit target package
   (Unsorted, `scratch`, when there is none; nothing asks): a `sound` item
   with a new tag beside the sound the line started from (`new_line::new_tag`:
   `<folder>\<character>_new_<first words>_<4 hex of the text>`, or
   `sound\dialog\<character>`), the tag the draft was given, or the tag of
   the sound it is heard in place of (`voice_takes::Becomes`). The sound's
   settings beside it hold its class, its subtitle and its lip movement, heard from the take
   ([sound-editor.md](../../tools/sound-edit/sound-editor.md)). The line is an
   entry `{tag, character, text, subtitle, beside, made: {by, voice}}` of the
   package's data item `dialogue/new-lines.json`: `made` marks it as made,
   and by whom. Keeping again updates both. The line ships in the package like
   any sound; the dataset and weights never enter it (`check_committable`).
5. **A batch** (`voice.newline.batch`, the screen's **Lines from a file**):
   lines pasted or a CSV (`new_line::parse_csv`) become one draft each.

### Words on the screen

A kept line's subtitle is the `subtitle:` of the sound's settings
(`<file>.sound.yaml`), and the build puts it in every map the sound goes in
(`workspace::cinematic::subtitle::show`). The game shows a subtitle only when
a script says so, `(cinematic_subtitle NAME SECONDS)`, with the words in the
scenario's list of subtitles, and names it after the last part of the sound's
path. So for a line the build:

| The map's scripts | What the build does |
|---|---|
| show a subtitle of that name | changes its words, and its time to the length of the new sound |
| play the sound by its path (`sound_impulse_start`, `sound_impulse_start_effect`) | puts the subtitle just before the call |
| play it by its name in the mission's dialogue (`ai_play_line`, `ai_play_line_at_player`, `ai_play_line_on_object`, `cs_play_line`) | the same, when that name is this sound and no other |
| play it by a name that is this sound or another, one of which is picked | nothing, and the build's notes say so |
| don't play it | nothing, and the build's notes say so |

The words are the same in every language the map has text in. A line is heard
whether its words could be shown or not. A cinematic made here shows its own
subtitles ([cinematics.md](cinematics.md#in-a-built-map)). The lines people
say in a fight are picked by the game with no script, so it has no place to
show words for them: that needs the engine, where a sound of the combat
dialogue is started.

### A step's numbers

Every number of Set up is a job event: the job's `Progress`, and its `Feed`
(`app/voices.rs`): the clips a transcription wrote out (`JobCtl::heard`,
after each batch of 16, with the clip's envelope read from its WAV), the
fine-tune's mean loss parsed from the sidecar's `loss 0.4123` progress
text (`loss_of`, `JobCtl::loss`) and the lines per epoch, the clips a dataset
build has kept (`JobCtl::found`, its `LineSource::reading` each map), and the first
count of the stage, which the time left runs from (`voice_setup::time_left`).
The job's `voice.dataset.status` entry carries the last `loss` and the
`epoch`.

## The batch

`app/voice_batch.rs` holds the rows of `voice.say_batch` and `voice.batch.*`. A row
is a line, its voice (its own, else the batch's), an output name (a clip
id) and optionally the `snd!` tag it is kept as. Rows are given one at a
time, pasted (one per line; `name<Tab>text` names a row) or read from a
text file of at most 1 MB.

`voice.batch.run` (`Batch::queue`) fails a row with
a problem at once (no text, no voice, a bad or repeated output name) and
queues the rest; `App::poll_voice_batch` then moves one step per call: a
queued row becomes `running`, the next call says it with
`App::voice_say` and `Engine::Clone` (not played), so each row is cached,
trimmed and levelled as `voice.clone.say` does it. The window calls it once
a frame; `voice.say_batch {wait}` runs it to the end. A row that fails
(for example, the model not installed yet, whose install starts) fails
alone with why, and the next run asks the failed rows again.

`voice.batch.save` (`App::voice_batch_save`) writes completed
lines as `sound` items in the edit target. Each item's identity is its target sound or clip
name. A tag names a sound as a whole, including every permutation.

A kept line gets its settings beside its WAV (`App::keep_line`), with the
mouth heard in it. `voice.commit` keeps a line into a package the same way,
except that a `class` given with its `tag` goes before the one below:

| The tag is | Class | Levels |
|---|---|---|
| a sound of the game | the replaced sound's own, kept at the build (`replace: true`) | those that have the sound |
| any other path, or none (an output name) | `mission_dialog`, or the one chosen for the line since | every level |

The levels come from the Index (`App::levels_with_line`). With no Index they
are the open level, when it has the sound, else the levels the voices'
datasets read the line from. A new line that is heard instead of a sound of
the game (`replaces`) is for the same levels.

A row needs an output name or a game line to replace (`Batch::blocked`). A row's failure is shown as a sentence
(`voice::readable`): a known failure says what to do, a
traceback is cut to its last line, and the whole text stays in the API's
`why`.

## Rules and limits

- Everything is written under `<data root>/voices/` or the caches dir,
  never in a checkout. `voice.commit` is the only step that copies a line
  into a package or a checkout, and only a line the user asked for. It
  refuses a path inside a `dataset` or `model` folder.
- No audio, transcript or weight is sent anywhere. The only network the
  clone uses is the install's one model download (`curl`).
- One background job at a time; a build or a train while one runs is
  `REFUSED`. The inventory's read is not a job. A line asked for before the model is installed starts the
  install and is `REFUSED` with `step: install`.
- Sounds whose decode needs the game's executable need it here too
  ([rich-editors.md](rich-editors.md)).
- The window keeps what it read of a voice for a few seconds (`voice_setup::FactsKept`)
  and looks again when a job ends.

## Evidence

- The filters, the resampler, the manifest, the reference pick and the
  build over invented maps: **Test** `voice/dataset/tests.rs`.
- The inventory: three games, an exact, normalised and fuzzy match, an ambiguous tag and a contested subtitle, a transcribed clip, an unmatched subtitle, the filters and paging, no text in the aggregate: **Test** `voice/inventory/tests.rs`; every file under `<data root>/voices` byte-identical after a read: **Test** `api/voice_inventory/tests.rs`.
- New lines: the setup chain end to end, the assistant's request and answer, three takes, Keep with its subtitle record, the CSV batch: **Test** `api/voice_newline/tests.rs` (fake sidecar and a fake program behind the assistant); the steps, the made list, Stop, the kept line's kind, lips and mark, the user's own voices: **Test** `api/voice_screen/tests.rs`; the tag and CSV rules: **Test** `app/new_line.rs`.
- The jobs, the install on first use, the clone's line and loudness, the
  fine-tune record: **Test** `api/voice_clone/tests.rs` (fake sidecar).
- The install stamp, the 16 kHz copy, `whisper-cli` and the refusal of `say` and `train`: **Test** `voice/tests.rs`
  (`resampling_keeps_the_length_in_time`,
  `the_sidecar_is_installed_only_by_a_matching_stamp_and_a_tool`,
  `transcribing_runs_whisper_cli_on_a_16_khz_copy_and_saying_is_refused`, a stand-in `whisper-cli` script).
- No cloning model runs here (see "The sidecar").

## Not verified

- New lines on a real disc: the setup chain's four steps in a row, the three takes' sound, the assistant's reply from a real program.
- That the game draws a kept line's subtitle outside a cutscene, and in a mission that was changed this way: the build is tested on invented maps only.
- The folders and speaker codes of `CHARACTERS` against a disc.
- That subtitle string ids are named as their sounds, and how many lines
  pair that way. `voice.inventory` on a disc answers it; not run on one yet.
- Reading a stored Halo 1 or Halo 3 dialogue sound on a real store, and how long the inventory of a whole disc takes.
- The radio thresholds on real radio and intercom lines, and Cortana's
  effected voice.
- The sidecar's install and `transcribe` against a real `whisper-cli` and model, and how
  long each takes.
- A non-Python cloning model for `say` and `train`.
- How a clone line sounds against the character's own lines.

## Related

- [announcer.md](announcer.md): the line pipeline the clone shares.
- [agent-api.md](agent-api/agent-api.md), "Voices".
- [tag-workspace.md](../../tools/workspace/tag-workspace.md): the tags extracted from the disc.
- [sound.md](../../formats/tags/sound.md): the `snd!` header and its class byte.
