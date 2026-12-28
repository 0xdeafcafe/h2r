# voice-f5

Local English F5-TTS v1 Base and Vocos on Burn. The binary reads local files,
and the library exposes `Model::load`, `Model::synthesize`, `Model::train`
and `Model::load_adapter`. No server, language runtime or Studio process is
needed for training or synthesis. Another program can run the binary as a
process of its own ([Answer requests](#answer-requests)) without linking the
model.

## Build

Run one build from the workspace root. The device argument comes before the
bundle directory. Each backend uses its default device.

| Device argument | Cargo flags after `scripts/agent-build cargo build -p voice-f5` |
|---|---|
| `cpu` (NdArray) | default features |
| `wgpu` (Apple Metal) | `--no-default-features --features metal` |
| `wgpu` (other graphics APIs) | `--no-default-features --features wgpu` |
| `cuda` | `--no-default-features --features cuda` |

Use the Metal feature on macOS. This enables native MSL matrix kernels.
The generic WGSL path can request 40 KiB of workgroup memory on a device
with a 32 KiB limit. Use `--release` for sustained CPU work.

On a Mac, this is the build to teach and to listen with:

```sh
cargo build --release -p voice-f5 --no-default-features --features metal
```

## Teach a voice and hear it

Two commands do the whole job from a shell, on the fastest device the program
was built for. Both tell how far they are on standard output, a line for each
step, and both go on where they were stopped when the same command is run
again.

```sh
voice-f5 teach BASE LINES.jsonl OUT [--steps N] [--rate R] [--seed N]
         [--rank N] [--batch N] [--held HELD.jsonl [--check N]]
         [--rest SHARE] [--for MINUTES]
         [--say WORDS.txt --every N [--like PART] [--tone calm|even|tense]]
voice-f5 samples BASE LINES.jsonl OUT WORDS.txt SAMPLES [--like PART]
         [--tone calm|even|tense] [--seed N]
```

`teach` learns from every row of `LINES.jsonl` ([its rows](#train-and-reload)).
It works in `OUT.part`, where it keeps its place every 25 steps, and names the
folder `OUT` once it is done. In it are `adapter.safetensors` and a `README.md`
with the numbers of the run, the rows that were left out and why, the licence
and the command that makes it again. With no `--steps` it makes one for each
row, 120 at least and 600 at most.

| Option | What it does | Default |
|---|---|---|
| `--batch` | rows a step is made from | 4 |
| `--rank` | how much is learnt on each layer | 32 |
| `--rate` | the highest rate, reached after a tenth of the steps | 0.0001 |
| `--held` | rows that are never learnt from. Every `--check` steps (25) it is tried on them, `held.tsv` keeps each loss, and the step with the lowest is the one that is kept | none, and the last is kept |
| `--rest` | leaves the device alone after each row, for that share of the time the row took | 0 |
| `--for` | stops after so many minutes and keeps its place. The same command goes on | runs to its end |

With `--say` it says each line of `WORDS.txt` before the first step, after every
`N` steps and at the end, always with one seed and one copied line, so that what
changes is what was learnt. Each point is a folder of `points` in the folder it
works in, named by its step (`00200`), with `01.wav`, `02.wav` and so on, and
the `adapter.safetensors` of that step. It prints `saying 1 of 3 after step 200`
for each line and `point 200: FOLDER` once the folder is whole. Studio reads
that output ([Teaching a voice](../../../docs/apps/studio/design/voice-teach.md)).

`samples` says each line of `WORDS.txt` twice, with the same seed and the same
copied line, and puts the takes side by side in `SAMPLES`: `01-untrained.wav`,
`01-trained.wav`, and so on, with `words.txt`, the list of what is said. They
are what the model made: not trimmed, not levelled and not cleaned. A take past
full scale is made quieter as a whole, and the output says by how much it was
over. The line that is copied is the one `--like` names by a part of its path,
or else the best for `--tone` ([The line that is copied](#the-line-that-is-copied)).
[samples.txt](samples.txt) has twelve lines to begin with. In a list of words,
a line that starts with `#` is passed over.

| Needs | How much | From |
|---|---|---|
| The base on the device | 1.3 GB | 643 MB of 16-bit weights, held as 32-bit |
| While it loads | 0.7 GB more | The file is read whole |
| What a step needs beside that | grows with the square of the longest row | All 22 blocks are differentiated, a row at a time, with 16 heads of frames by frames in each. Not measured |
| `OUT` | about 62 MB, and four times that for its place until it is done | rank 32 on every dense layer |
| `SAMPLES` | 48 KB for each second | 24 kHz, 16-bit |

## The line that is copied

A take has the sound and the delivery of the line it copies, so the choice
matters as much as what is taught. `lines` lists every row with its numbers,
the best to copy first:

```sh
voice-f5 lines LINES.jsonl [--tone calm|even|tense]
```

A row is only scored when it is 4 to 9 seconds long, has a pitch, and has at
most 0.1 per mille of its samples within 0.2 dB of full scale. The score is
against the other rows of the same voice (`scores` in `src/measure.rs`):

| Counts for | What |
|---|---|
| 0.40 | how much there is under 300 Hz |
| 0.43 | how near the middle pitch is to the tone asked for: calm is a fifth of the way up her lines, even half way, tense 85% |
| 0.10 | a length near 6 seconds |
| 0.07 | words that were written for it and not heard |

The line is readied as F5 readies one: what is under -42 dBFS goes from both
ends, 50 ms of silence is put after it, and a quiet one is lifted to an RMS of
0.1. Words get the spaces the base was taught with, `Slip- space` and
`wait ...`, both here and in teaching.

## Whose voice it is

```sh
voice-f5 alike NET.safetensors HELD.jsonl TAKE.wav...
```

`NET.safetensors` is
[WeSpeaker ResNet34-LM](https://huggingface.co/aufklarer/WeSpeaker-ResNet34-LM-MLX)
(MIT, made from the CC-BY-4.0 weights of the WeSpeaker authors), a network that
tells speakers apart. For each take it prints the cosine to the middle of the
held-back lines, the mean cosine to each of them, what is under 300 Hz, the
pitch and the length. A take that is one of those lines is compared with the
others, which gives the top of the scale. Lines of somebody else give the
bottom. Use it to choose between takes. It does not tell that one is good.

## What each step loses

Three commands tell where a voice is lost. `again` takes a line to a mel and
back through Vocos. `fill` makes a part of a line again with the rest of it as
what is copied, as F5's `speech_edit.py` does. `differ` tells how far a take is
from the recording it keeps the timing of.

```sh
voice-f5 wgpu BUNDLE again LINE.wav OUT.wav
voice-f5 wgpu BUNDLE fill ROWS.tsv
voice-f5 wgpu BUNDLE adapted ADAPTER.safetensors fill ROWS.tsv
voice-f5 differ REAL.wav TAKE.wav...
```

A row of `ROWS.tsv` is the line's WAV, the words of all of it, from and to in
seconds, the WAV to write and the seed, with tabs.

| `differ` prints | What it is |
|---|---|
| `mel dB`, `by thirds` | the mean distance of the two log mels where the recording sounds, and in the low, middle and high third of the bands |
| `colour dB` | how much more of each third the whole take has |
| `tune, was and is` | the span of the pitch in semitones, the tenth at either end left out |
| `pitch`, `voiced` | the middle difference in pitch in semitones, and how much of what the recording voices the take voices too |
| `late` | by how much the take was moved to lie on the recording, 60 ms at most |

`colour` and `tune` fit any take of the same words. The others need its timing.
Each is laid at its own loudness first. The measurements are in a
[note](../../../docs/platform/voice-f5/notes/2026-12-28-where-her-voice-is-lost.md).

## Inputs

Supply the three files below from the
[F5TTS-v1-Base-MLX-fp16 bundle](https://huggingface.co/aufklarer/F5TTS-v1-Base-MLX-fp16/tree/685e88161a2841a5f102a6f8094613ba7131e350).
The runner reads safetensors directly, expands the weights to float32 and
uses the v1 Base architecture. It expects untransposed convolution weights
and the bundle's exact tensor names. The base weights are CC-BY-NC-4.0: not
for commercial use. Check the model terms before distribution.

- `model.safetensors` contains the DiT and text layers.
- `vocos.safetensors` contains the Vocos decoder.
- `vocab.txt` indexes characters by line. This frontend accepts English
  transcripts and rejects missing symbols. It does not convert pinyin.

Audio must be 24 kHz mono PCM16 WAV, 512 to 480,000 samples. Use the actual
reference transcript and keep it short. Sequence length is capped at 3,072
mel frames, including the reference. Attention memory grows quadratically.

## Synthesize

Set `BUNDLE` to the directory containing the three files. A single call
writes a WAV and a matching `.mel.f32` file of little-endian float32 values
in frame order, with 100 bins per frame.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" say ref.wav "Reference transcript." "New line." out.wav 32 0
```

The optional last arguments are Euler steps (default 32), seed (default 0)
and an initial noise file. Explicit noise uses the full sequence including
the prompt, with the same layout as the mel file. The sampler uses classifier-free
guidance 2, sway −1 and the duration estimate and prompt spacing of
[F5-TTS](https://github.com/SWivid/F5-TTS/blob/main/src/f5_tts/infer/utils_infer.py).

For `batch`, each tab-separated row contains the arguments after `say`,
without a header, quotes or escapes. Paths are relative to the working
directory. A batch loads the weights once.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" batch lines.tsv
```

## Train and reload

Provide a training-only JSONL manifest. Each row needs a WAV path (absolute
or relative to the manifest) and its exact transcript. Select the split
before calling the trainer. It consumes every row and ignores additional
metadata. Reserve test lines and cloning prompts separately.

```json
{"path":"dataset/line.wav","text":"An example transcript."}
```

The four arguments after the manifest are updates, the highest learning rate,
random seed and checkpoint path. Each update uses four utterances. The trainer
shuffles the rows without replacement each epoch.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" train train.jsonl 120 0.0001 42 voice.safetensors
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" adapted voice.safetensors lines.tsv
```

Training uses [F5 conditional flow matching](https://github.com/SWivid/F5-TTS/blob/main/src/f5_tts/model/cfm.py).
It samples a uniform time on the straight path from noise to the target mel,
zeros a random contiguous fraction (70–100%) of the clean conditioning mel,
and fits the target minus noise with MSE on the missing frames. Independent
draws drop audio with probability 0.3 and both conditions with probability
0.2. The initial and final probes replay one example from the training set
with identical noise, time and mask. They measure optimization only.

The rest of the recipe is that of F5's
[fine-tune](https://github.com/SWivid/F5-TTS/blob/main/src/f5_tts/train/finetune_cli.py):
AdamW with a decay of 0.01, a rate that goes up in a straight line and then
down to nothing, gradients that are scaled when they are longer than 1
together, and averaged weights. Two things differ. The rows of a step are
added up one at a time, each counted by its hidden frames, so nothing is
padded and the memory is that of one row. And an adapter is learnt where F5
learns every weight, with a peak rate of 0.0001 where F5 takes 0.00001.

The adapter has rank and alpha 32, or `--rank`. It targets every dense layer:
the four text blocks, the way in, the time, all seven in each of the 22 blocks
and the way out. The 334 float32 tensors use `.lora_A.weight` [rank, input] and
`.lora_B.weight` [output, rank]. The base's convolutions and letters, and Vocos,
stay frozen. A checkpoint holds the average of the adapter only. One that has
fewer layers or another rank loads as it is.

## Answer requests

`voice-f5 serve BUNDLE` reads one JSON request a line on standard input and
answers on standard output, on the fastest device it was built for (`cuda`,
then `wgpu`, then `cpu`). Requests are answered in turn. Lines before an answer
tell how far it is. What goes wrong with a request is its answer, and the next
one is read.

```json
{"op": "say", "params": {"text": "New line.", "speed": 1.0, "seed": 0, "reference": {"path": "ref.wav", "text": "Reference transcript."}, "checkpoint": "voice.safetensors", "out": "out.wav"}}
{"op": "train", "params": {"manifest": "train.jsonl", "out": "model", "steps": 300}}
```

```json
{"progress": {"stage": "train", "done": 12, "total": 300, "text": "loss 0.6312"}}
{"ok": {"checkpoint": "model/voice-1767225600.safetensors", "steps": 300, "clips": 212, "left_out": 1, "on": "wgpu"}}
{"error": "ref.wav must be 24 kHz mono PCM16, got ..."}
```

| Op | Asked with | Answered with |
|---|---|---|
| `hello` | nothing | `model`, `on` (the device) |
| `say` | `text`, `reference`, `out`; `speed` (0.25 to 4, default 1), `seed` (default 0), `checkpoint` | `out`, `on`. 32 steps. A take past full scale is made quieter |
| `train` | `manifest`, `out` (a folder); `steps`, `rate` (default 0.0001), `seed` (default 42) | `checkpoint`, a file of its own in that folder, `steps`, `clips` and how many lines were `left_out` |

`train` leaves out a line it can't use, and says how many and why the first
was. With no `steps` it makes one update for each line, 120 at least and 600 at
most. That number is a reckoning: nobody has listened to what others give. The
base stays loaded between lines, and the process ends after ten minutes with
nothing asked, or at once when standard input closes, whatever it is making.

## Re-export a loud take

`say` makes a take past full scale quieter as a whole. To choose the gain
instead, decode the original floating-point mel with
a fixed linear gain before quantization. Only Vocos is loaded. Gain is
relative to the raw decoder output before reference RMS compensation.
The command rejects gains that would reach full scale.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" vocode out.mel.f32 quieter.wav 0.25
```
