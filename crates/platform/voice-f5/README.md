# voice-f5

Local English F5-TTS v1 Base and Vocos on Burn. The binary reads local files,
and the library exposes `Model::load`, `Model::synthesize`, `Model::train`
and `Model::load_adapter`. No server, language runtime or Studio process is
needed for training or synthesis.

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

## Inputs

Supply the three files below from the
[F5TTS-v1-Base-MLX-fp16 bundle](https://huggingface.co/aufklarer/F5TTS-v1-Base-MLX-fp16/tree/685e88161a2841a5f102a6f8094613ba7131e350).
The runner reads safetensors directly, expands the weights to float32 and
uses the v1 Base architecture. It expects untransposed convolution weights
and the bundle's exact tensor names. Check the model terms before distribution.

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

## Re-export a loud take

The default WAV matches the Swift PCM16 export, which saturates over-range
samples. To preserve the peaks, decode the original floating-point mel with
a fixed linear gain before quantization. Only Vocos is loaded. Gain is
relative to the raw decoder output before reference RMS compensation.
The command rejects gains that would reach full scale.

```sh
nice -n 15 target/debug/voice-f5 wgpu "$BUNDLE" vocode out.mel.f32 quieter.wav 0.25
```
