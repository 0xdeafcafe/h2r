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
         [--say WORDS.txt --every N [--like PART]]
voice-f5 samples BASE LINES.jsonl OUT WORDS.txt SAMPLES [--like PART] [--seed N]
```

`teach` learns from every row of `LINES.jsonl` ([its rows](#train-and-reload)).
It works in `OUT.part`, where it keeps its place every ten steps, and names the
folder `OUT` once it is done. In it are `adapter.safetensors` and a `README.md`
with the numbers of the run, the rows that were left out and why, the licence
and the command that makes it again. With no `--steps` it makes one for each
row, 120 at least and 600 at most.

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
or else one of 3 to 10 seconds nearest 7, a subtitled one before any other.
[samples.txt](samples.txt) has twelve lines to begin with. In a list of words,
a line that starts with `#` is passed over.

| Needs | How much | From |
|---|---|---|
| The base on the device | 1.3 GB | 643 MB of 16-bit weights, held as 32-bit |
| While it loads | 0.7 GB more | The file is read whole |
| What a step needs beside that | grows with the square of the longest row | Four blocks are differentiated, with 16 heads of rows by rows in each. Not measured |
| `OUT` | 1.2 MB, and 3.7 MB for its place until it is done | 303,904 numbers, three times |
| `SAMPLES` | 48 KB for each second | 24 kHz, 16-bit |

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
[speech-swift F5TTS](https://github.com/soniqo/speech-swift/tree/v0.0.30/Sources/F5TTS).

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

The four arguments after the manifest are updates, Adam learning rate,
random seed and checkpoint path. Each update uses one utterance. The trainer
shuffles the rows without replacement each epoch.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" train train.jsonl 120 0.0002 42 voice.safetensors
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" adapted voice.safetensors lines.tsv
```

Training uses [F5 conditional flow matching](https://github.com/SWivid/F5-TTS/blob/main/src/f5_tts/model/cfm.py).
It samples a uniform time on the straight path from noise to the target mel,
zeros a random contiguous fraction (70–100%) of the clean conditioning mel,
and fits the target minus noise with MSE on the missing frames. Independent
draws drop audio with probability 0.3 and both conditions with probability
0.2. The initial and final probes replay one example from the training set
with identical noise, time and mask. They measure optimization only.

The adapter has rank and alpha 8. It targets attention Q, V and output plus
the feed-forward down projection of blocks 18–21, and the final mel
projection. The 34 float32 tensors use `.lora_A.weight` [rank, input] and
`.lora_B.weight` [output, rank]. The base and Vocos stay frozen. Checkpoints
contain the adapter only. Training starts fresh and does not resume Adam state.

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
| `say` | `text`, `reference`, `out`; `speed` (0.25 to 4, default 1), `seed` (default 0), `checkpoint` | `out`, `on`. 32 steps. A take past full scale is made quieter, where `say` on the command line cuts it off |
| `train` | `manifest`, `out` (a folder); `steps`, `rate` (default 0.0002), `seed` (default 42) | `checkpoint`, a file of its own in that folder, `steps`, `clips` and how many lines were `left_out` |

`train` leaves out a line it can't use, and says how many and why the first
was. With no `steps` it makes one update for each line, 120 at least and 600 at
most. That number is a reckoning: nobody has listened to what others give. The
base stays loaded between lines, and the process ends after ten minutes with
nothing asked, or at once when standard input closes, whatever it is making.

## Re-export a loud take

The default WAV matches the Swift PCM16 export, which saturates over-range
samples. To preserve the peaks, decode the original floating-point mel with
a fixed linear gain before quantization. Only Vocos is loaded. Gain is
relative to the raw decoder output before reference RMS compensation.
The command rejects gains that would reach full scale.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" vocode out.mel.f32 quieter.wav 0.25
```
