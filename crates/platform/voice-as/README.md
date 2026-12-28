# voice-as

A recorded line in another person's voice. Somebody acts the line, and the
words, the timing and the tune stay theirs while the voice becomes that of the
person whose recordings are given. It is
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

## Terms

| What | Terms |
|---|---|
| kNN-VC's code and its HiFi-GAN | MIT |
| WavLM-Large | CC-BY-SA-3.0, the licence its model card points to |

The weights, the recordings and what is made of them are never committed.

## Limits

- The sound ends at 8 kHz, as this HiFi-GAN speaks at 16 kHz.
- The accent and the way of speaking are those of whoever acts the line.
- A sound the voice never makes in its lines comes from the nearest one it
  does. The [note](../../../docs/platform/voice-f5/notes/2026-12-28-where-her-voice-is-lost.md)
  has what nine minutes of lines give.
