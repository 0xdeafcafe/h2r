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

### The quick version, by numbers

`say` with `clear`, on the same 12 lines (`4-quick.sh`, `8-score.sh`).

- Bands: from 8 to 16 kHz the takes are within 3 dB of her own lines, where
  there was nothing. From 4 to 8 kHz they are 0 to 5 dB brighter than her.
- Likeness by the speaker network stays within 0.03 of the old takes on her
  lines. On the seven of the two actresses it moves both ways, from -0.15 to
  +0.03.
- On those seven, moments that are voiced in both the line and the take fell
  from 55 to 95% to 31 to 88%, and five of the seven are lower. It may be heard
  as roughness.
- Whisper hears every word of all 12.

Nobody has listened to them.

### RVC on Burn, by numbers

| Check | Result |
|---|---|
| ContentVec against the publisher's own values for its silence file | 114,432 values, alike 0.999995, furthest off 0.039 |
| Her two lines through the published voice's own ear and back | pitch 0.10 and 0.11 semitones off, 99% of the voiced moments, bands within 1.5 dB up to 16 kHz |
| Losses at step 1 | against 4.04, fooled 3.85, unlike 14.9, mel 21.6, apart 5.5 |

The pitch network has no published values to be held against.

**The teaching goes wrong.** Mel was 21 to 24 in steps 1 to 5, 30 at step 25
and 52 at step 50, where it should stay near 20 and fall. The first step gives
the same losses with the layers as convolutions and as products, so what is
worked out going forward is not what differs. What is wrong is not known.

A step took 21 s with Burn's own slopes for convolutions, and 4.4 s with the
judges' and the voice's layers as products (`Conv::product` in
`src/layers.rs`), on an M1 Max that other programs were using too.
