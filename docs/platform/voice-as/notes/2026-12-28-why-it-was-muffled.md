# Why the converted voice was muffled

Evidence for [voice-as](../../../../crates/platform/voice-as/README.md).
Nothing here states what the code does today.

## 2026-12-28

The owner heard kNN-VC's takes made at commit c73b3f3d98 and said that they
sound like her, and that they are muffled and of low quality.

### What is on the disc

All 282 of her lines in the data set were read back with `h2 sound`: 110 are
mono at 32 kHz and 172 at 44.1 kHz. Of the 162 that were taught, 73 are at
32 kHz (4.3 minutes) and 89 at 44.1 (5.1 minutes).

Her two held-back lines, in dB beside their own 300 Hz to 4 kHz, by ffmpeg.
"Rebuilt" is kNN-VC from her other lines.

| Band | `l07_2500` disc | Studio's copy | Rebuilt | `l07_2610` disc | Studio's copy | Rebuilt |
|---|---|---|---|---|---|---|
| 2 to 4 kHz | -13.7 | -13.8 | -13.9 | -11.9 | -12.1 | -11.1 |
| 4 to 6 | -21.8 | -22.4 | -22.4 | -16.2 | -16.9 | -16.8 |
| 6 to 8 | -18.7 | -20.5 | -24.2 | -14.2 | -15.9 | -19.0 |
| 8 to 10 | -16.5 | -20.1 | nothing | -16.6 | -20.0 | nothing |
| 10 to 13 | -18.9 | -28.5 | nothing | -20.0 | -29.4 | nothing |
| 13 to 16 | -24.4 | nothing | nothing | -26.3 | nothing | nothing |

So there are two causes, and they add up:

1. The vocoder speaks at 16 kHz. Her voice is as strong from 8 to 13 kHz as
   from 4 to 6, and all of that is gone. It is the larger loss.
2. From 6 to 8 kHz the take is 5 dB short. Studio's dull copies are 2 dB of
   that, and the two networks the other 3 to 4.

Below 6 kHz the take is within about 1 dB of her. Nobody has listened to her line
cut at 8 kHz beside the whole one yet, which is what would settle it.

How to do it again: `1-disc.sh` and `bands.sh` in
`~/Library/Caches/h2recomp/voice-clone/rvc/`.
