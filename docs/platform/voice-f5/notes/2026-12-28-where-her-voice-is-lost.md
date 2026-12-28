# Where her voice is lost

Evidence for [voice-f5](../../../../crates/platform/voice-f5/README.md) and
[voice-as](../../../../crates/platform/voice-as/README.md). Nothing here
states what the code does today.

## 2026-12-28

At commit ee0ee5558d, on an M1 Max. Five of the ten held-back lines, 4.1 to
6.4 s. The owner's verdict on the takes before this: none is good enough, and
the taught ones no better than the untaught.

**Alike** is the cosine of a WeSpeaker print to the middle of the 162 lines
that were taught (`voice-f5 alike`). **Mel** and **pitch** are how far a take
is from the recording, moment by moment (`voice-f5 differ`). **Tune** is the
span of the pitch, the tenth at either end left out.

| Step | Alike | Mel | Pitch off by | Tune |
|---|---|---|---|---|
| Her recordings | 0.83 (0.71 to 0.91) | 0 | 0 | 9.7 semitones |
| To a mel and back through Vocos | 0.82 | 1.5 dB | 0.1 semitones | 9.7 |
| Whole lines said by the base | 0.71 | not on one clock | | 7.9 |
| Whole lines said by the taught voice | 0.78 | not on one clock | | 7.7 |
| Two other people of the game | 0.15 to 0.21 | | | |

The middle third of each line made again, with the rest of it given. These are
cuts of 1.5 to 2.2 s, which score lower by being short.

| The cut | Alike | Mel | Pitch off by |
|---|---|---|---|
| Her recording | 0.74 | 0 | 0 |
| Through Vocos | 0.73 | 2.2 dB | 0.1 semitones |
| Filled in by the base | 0.66 | 11.9 dB | 1.5 |
| Filled in by the taught voice | 0.70 | 10.2 dB | 1.7 |

F5's own [samples](https://swivid.github.io/F5-TTS/), with the reference and
the words of each, seed 0. Their page is of the
paper, whose weights came before v1 Base, so this compares likeness and not
samples.

| Sample | Alike to its reference, theirs | Ours |
|---|---|---|
| 1 | 0.79 | 0.77 |
| 2 | 0.75 | 0.77 |
| 3 | 0.80 | 0.83 |

One text with five references of 7.4 to 11.3 s gives 0.64 to 0.72.

So the mel, Vocos and the choice of reference are not where she is lost, and
nothing points at the port. It is where F5 makes a mel from words. Most of the
lower tune comes from one line, where hers spans 15 semitones and F5's 9.5.

### Our copies of her lines are dull

The two lines read back from the disc (`h2 sound`) are 32 kHz mono Xbox ADPCM.
The data set's copy at 24 kHz (`resample` in
`crates/apps/studio/src/voice/dataset.rs`, a low-pass at 10.8 kHz and linear
interpolation) has less treble than a clean one:

| Band from | `l07_2500` | `l07_2900` |
|---|---|---|
| 4 kHz | -0.6 dB | -0.7 dB |
| 6 kHz | -1.8 | -1.7 |
| 8 kHz | -3.1 | -3.0 |
| 10 kHz | -7.5 | -7.4 |

Everything above was measured with those copies, and she was taught from them.
Three lines said by the base from a clean copy of `l07_2900` score 0.74 and
from ours 0.72, with one seed. That is too little to call a difference.

### Said by a person, in her voice

`voice-as`, with the 162 lines as the pool. The actresses are from
[CREMA-D](https://github.com/CheyneyComputerScience/CREMA-D) (ODbL). The
synthetic voice is the F5 base copying one of them.

| Line | Alike before | After | Pitch off by |
|---|---|---|---|
| Two of her lines, heard and said again | 0.81 | 0.72 | 0.9 semitones |
| The same two, from the moments of her other lines | 0.81 | 0.73 | 0.9 |
| Three of her lines said by the synthetic voice | 0.13 to 0.21 | 0.68 to 0.78 | 1.9 to 2.0 |
| Seven lines of two actresses, 2.3 to 4.2 s | -0.08 to 0.15 | 0.38 to 0.61 | 1.2 to 4.2 |
| Six of her own lines of 2.2 to 2.9 s | 0.55 to 0.80 | | |

Whisper hears every word of the fourteen lines but one (`road` for
`route`). The fall from 0.81 to 0.72 is not the missing treble, which the
likeness never hears: it is what the two networks lose. The port was not
compared with the publisher's own output.

### Converters that are open

From their own pages, model lists and abstracts. Only kNN-VC was run. No
runtime for ONNX is in the repository, so each one means a port to Burn.

| Converter | Terms | Files | Rate | Teaching | What its makers report | To port |
|---|---|---|---|---|---|---|
| [kNN-VC](https://github.com/bshall/knn-vc) | MIT, WavLM CC-BY-SA-3.0 | `.pt`, 1.3 GB, 421 MB used | 16 kHz | none | more alike than earlier ones, words as clear | done, `voice-as` |
| [RVC](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI) v2 | MIT | `.pt`: HuBERT 189 MB, pitch 181 MB, voice 73 MB and 142 MB to teach against | up to 48 kHz | on her lines, 10 minutes or more advised | none read | three networks, and teaching against a second one |
| [Chatterbox](https://github.com/resemble-ai/chatterbox) VC | MIT | safetensors, 1.06 GB | 24 kHz | none | none read | tokeniser, speaker print, flow, vocoder |
| [FreeVC](https://github.com/OlaWod/FreeVC) | MIT, WavLM as above | `.pth`, on a file share | 16 or 24 kHz | none | none read | a VITS after the WavLM of `voice-as` |
| [OpenVoice 2](https://github.com/myshell-ai/OpenVoice) | MIT | `.pth`, 131 MB | not read | none | less alike than Seed-VC, by the latter's paper | the smallest |
| [Seed-VC](https://github.com/Plachtaa/seed-vc) | GPL-3.0, archived | `.pth`, 0.1 to 0.8 GB and more networks | up to 44.1 kHz | optional | more alike than OpenVoice and CosyVoice | its terms would reach what links it |

### What the numbers cannot tell

- The likeness is a network's. It hears nothing above 7.6 kHz. It rose by 0.07 with teaching, and the owner
  heard no difference.
- Mel and pitch count a line said well in another way as a fault.
- None tells acting, or whether a take is pleasant to hear.
