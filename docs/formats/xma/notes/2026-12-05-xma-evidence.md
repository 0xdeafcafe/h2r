# XMA2 decoder evidence

Evidence for [xma.md](../xma.md). Nothing here states what the code does.

## 2026-12-05

Method: the decoder against FFmpeg's XMA2 decoder on `guardian.map` sounds. Reproduce: `cargo xtask test --disc -p xma` (`tests/ffmpeg_oracle.rs`, `tests/disc.rs`).

| Fact | Label | Source |
|---|---|---|
| Output equals FFmpeg's XMA2 decoder on guardian.map sounds, offset 64 samples | S | `tests/ffmpeg_oracle.rs` checks it |
| Every local guardian.map permutation decodes; frames, trims and chunk sample counts agree | S | `tests/disc.rs` checks it |
| Chunk buffer ends sum to the decoded samples less the end trim; sample size is that less the first chunk's buffer start | S | `tests/disc.rs` checks it |
| Sample rate index 1 is 44.1 kHz | S | the band layout parses only at the 44.1 and 48 kHz nominal rates; a game run would settle it |
| Channel layout byte: 0 mono, 1 stereo, 2 four channels as two stereo streams | S | `tests/disc.rs` decodes all three; 3 as 5.1 is supposed |
| DCT-IV, half IMDCT and overlap | Test | `transform::tests` |
| Prefix codes, bit reader, packet header, frame splitting | Test | `huffman::tests`, `bits::tests`, `packet::tests` |
