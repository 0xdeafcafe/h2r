# voice-as

A recorded line in another person's voice. Somebody acts the line, and the
words, the timing and the tune stay theirs while the voice becomes that of the
person whose recordings are given. There are two ways: one taught on those
recordings ("A voice that is taught"), and one that needs no teaching. That is
[kNN-VC](https://github.com/bshall/knn-vc) ([paper](https://arxiv.org/abs/2305.18975))
on Burn. Nothing is taught, nothing is fetched and no other language is needed.

```
line.wav ──► hear ──► a row of 1,024 values every 20 ms
                          │  each becomes the average of the 4 rows
her lines ─► hear ──► pool┘  of the pool that point most the same way
                          ▼
                        speak ──► 16 kHz sound, as loud as the line
```

| Part | File | What it is |
|---|---|---|
| `hear` | `src/hear.rs` | WavLM-Large: its convolutions and 6 of its 24 layers |
| `swap` | `src/lib.rs` | cosine of every row against every row of the pool |
| `speak` | `src/speak.rs` | the paper's HiFi-GAN, the one taught on matched rows |
| `torch` | `src/torch.rs` | reads the tensors of a `.pt` file. Nothing in the file is run |
| `bundle` | `src/bundle.rs` | the two networks in one `safetensors` file |

## Build and run

```sh
cargo build --release -p voice-as --no-default-features --features metal
voice-as weights WavLM-Large.pt prematch_g_02500000.pt voice-as.safetensors
voice-as say voice-as.safetensors LINES.jsonl JOBS.tsv
```

`weights` is run once, on the two files of the
[v0.1 release](https://github.com/bshall/knn-vc/releases/tag/v0.1). They are
1.3 GB, and what is kept of them is 421 MB.

`LINES.jsonl` has a row with a `path` for each recording of the voice, as
`voice-f5 teach` reads it. `JOBS.tsv` has a row for each line to make, with
tabs: the WAV, where to write it, and how many moments are averaged (4 in the
paper). With 0 the line is only heard and said again, which shows what the two
networks lose by themselves. A line that is one of `LINES.jsonl` is made from
the others.

A WAV may have any rate and any number of channels. A line is 0.1 to 30 s.

A row of `JOBS.tsv` is `LINE.wav OUT.wav NEAR`, with `clear` after it for a take at
32 kHz (`src/clear.rs`): the balance of the bands comes from the moments of her
lines the take was made from, and all above 7.5 kHz is their own sound.

## A voice that is taught

`act` is [RVC](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI)
version 2 at 32 kHz. Its voice is taught on one person's lines, so nothing is
averaged and the sound goes up to 16 kHz.

```
line.wav ─┬► content ─► what is said, 768 values every 20 ms
          │              │ moved towards the nearest of her lines
          └► pitch ───► the tune in Hz every 10 ms, moved to her middle
                         ▼
                       make ──► 32 kHz sound that rises and falls as the line
```

| Part | File | What it is |
|---|---|---|
| `Actor` | `src/act/mod.rs` | a recording in, a take out. `say` tells each stage and stops when told to |
| `content` | `src/act/content.rs` | ContentVec, 12 layers |
| `pitch` | `src/act/pitch.rs` | RMVPE |
| `make` | `src/act/make.rs` | the voice: a VITS that is given a sine at the pitch |
| `judge` | `src/act/judge.rs` | the nine networks it is taught against |
| `teach` | `src/act/teach.rs` | the lesson, the steps and the place to go on from |

```sh
voice-as act-weights hubert_base.pt rmvpe.pt f0G32k.pth f0D32k.pth FOLDER
voice-as lesson FOLDER/ears.safetensors LINES.jsonl lesson.safetensors
voice-as teach FOLDER/base.safetensors lesson.safetensors held.safetensors OUT STEPS [MINUTES] [REST]
voice-as probe FOLDER/base.safetensors lesson.safetensors FRAMES slopes LOSS [PART OF A NAME]
voice-as probe FOLDER/base.safetensors lesson.safetensors FRAMES overfit LOSSES STEPS RATE
voice-as act FOLDER/ears.safetensors OUT/voice-STEP.safetensors JOBS.tsv
```

The four files are those of
[lj1995/VoiceConversionWebUI](https://huggingface.co/lj1995/VoiceConversionWebUI)
(`f0G32k` and `f0D32k` of `pretrained_v2`). A row of `JOBS.tsv` is
`LINE.wav OUT.wav SHIFT HERS`: semitones up or `auto`, and from 0 to 1 how far what
is heard is moved to her own lines. `auto` brings the middle of the line's pitch
to hers, which also takes away how high it was acted.

`teach` keeps its place in `OUT/going.safetensors` every 100 steps, and the same
call goes on from there. `MINUTES` stops it after so long. `REST` leaves the
device alone after each step for that share of the time it took. Every 250
steps a voice is kept and scored on `held.safetensors`, a lesson of lines that are
never taught, in `OUT/held.tsv`. It stops when three scores in a row are no better
than the best.

A line recorded below 32 kHz is taught as a second person, so that it tells how
she speaks and not that she is muffled. `h1_speech` (an example of `h1-assets`) and
`h3_speech` (of `h3-assets`) write somebody's lines from your own discs.

`probe` finds what is wrong with teaching, on one batch cut to `FRAMES`. `slopes`
holds the slope Burn gives each kind of layer against what the loss does when
the layer is moved: each row begins with the ratio over a long step and over one
a tenth as long. The second is 1 when the slope is right. The first is off where
the loss bends. Name a part of the layers to measure only those: the memory a
device takes grows with every measurement.
`overfit` teaches that batch alone, with any of `against,mel,apart,unlike,fooled`.

`again EARS BASE LINE.wav OUT.wav` makes a recording again through the voice's own
ear, the most it can give. `check EARS LINE.wav KNOWN.npy` compares what
ContentVec hears with numbers from its publisher. `bands FILE.wav...` prints how
strong each band is beside 300 Hz to 4 kHz.

## Terms

| What | Terms |
|---|---|
| kNN-VC's code and its HiFi-GAN | MIT |
| WavLM-Large | CC-BY-SA-3.0, the licence its model card points to |
| RVC's code, VITS and HiFi-GAN, which it is made from | MIT |
| ContentVec | MIT |
| RVC's published weights (`hubert_base`, `rmvpe`, `f0G32k`, `f0D32k`) | MIT on the model card. The terms file beside them adds, in Chinese, that the software is for research only and that who uses it or spreads its sound answers for it |

The weights, the recordings and what is made of them are never committed.

## Limits

- Burn 0.20.1 gives a wrong slope for the input of a convolution whose stride is
  over 2, when two or more samples are left past the last window. `whole` in
  `src/layers.rs` cuts them off first. A run that has shown `teach` to get better
  with it is still to be made.
- kNN-VC's own sound ends at 8 kHz, as its HiFi-GAN speaks at 16 kHz.
- The accent and the way of speaking are those of whoever acts the line.
- A sound the voice never makes in its lines comes from the nearest one it
  does. The [note](../../../docs/platform/voice-f5/notes/2026-12-28-where-her-voice-is-lost.md)
  has what nine minutes of lines give.
