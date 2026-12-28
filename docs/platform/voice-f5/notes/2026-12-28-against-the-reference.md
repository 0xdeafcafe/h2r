# voice-f5 against F5's own code

Evidence for [the crate's page](../../../../crates/platform/voice-f5/README.md).
Nothing here states what the code does today.

## 2026-12-28

Read against [F5-TTS](https://github.com/SWivid/F5-TTS) at be7dfb6215, its
release 1.0.0 (the one that came with v1 Base), the
[paper](https://arxiv.org/abs/2410.06885) (sections 4 and 5), the
[model card](https://huggingface.co/SWivid/F5-TTS) and the
[settings of Vocos](https://huggingface.co/charactr/vocos-mel-24khz/blob/main/config.yaml).
By reading, at commit 550b197ad9. The takes were not compared with F5's own.

### The same

| What | Where F5 has it |
|---|---|
| Mel: 24 kHz, 1024, hop 256, 100 HTK bands, magnitude, natural log from 1e-5, centred with reflected ends | `get_vocos_mel_spectrogram` in `model/modules.py` |
| 32 even steps through sway -1, guidance 2, Euler | `utils_infer.py`, `CFM.sample`, paper section 5 |
| A quiet reference is lifted to an RMS of 0.1 and the take is put back. A loud one is left | `infer_batch_process` |
| Length: the reference's frames for each byte of its words, times the bytes to say. Under 10 bytes at 0.3 of the speed. One frame more than the reference or the words at least | `infer_batch_process`, `CFM.sample` |
| Words to copy end in a full stop and two spaces | `preprocess_ref_audio_text`, `infer_batch_process` |
| Network: rotary on all heads, fillers of the text masked after each block, both norms | `backbones/dit.py`, `configs/F5TTS_v1_Base.yaml` |
| The loss: 70 to 100% hidden, sound dropped at 0.3, both at 0.2, even times | `CFM.forward` |
| Weights: the first values of four tensors, against `model_1250000.safetensors` by range requests, equal at 16 bits | model card |

### Different, and mended

| What | F5 | Here before |
|---|---|---|
| Spaces in the words | 1.0.0 puts one before a piece of two characters or more after a hyphen, a bracket or a letter: `Slip- space`, `both ...`. It is in all the text v1 Base was taught with. It was taken out on 2026-12-26 (e89d9c7d45), after the weights | none, in saying and in teaching |
| The ends of the reference | under -42 dBFS goes, then 50 ms of silence | as recorded |
| What is taught | every weight | rank 8 in 4 of 22 blocks |
| Rate | up over the warm-up, then down to nothing | the same throughout |
| Rows a step | 3,200 frames | one row |
| Gradients | at most 1 long together | not limited |
| Weights used | averaged (ema-pytorch, power 2/3) | the last |
| Optimiser | AdamW, decay 0.01 | Adam |

### Different, and left

| What | Why |
|---|---|
| Vocos is cut with "same" ends where its settings say "center" | the same sound 128 samples later, and 256 samples longer |
| Rows to learn from are lifted to an RMS of 0.1 when quiet. F5 takes them as they are | it is what a reference is given when a line is said |
| An adapter of rank 32 on every dense layer at 0.0001, not every weight at 0.00001 | what a whole fit goes on from is 5.4 GB, written again and again. The adapter's is 0.25 GB |
| Text for more than 30 s in all is refused, not cut in pieces | no line is that long |
