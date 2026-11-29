import decode from "@audio/decode-wma";

// The disc worker loads the single-threaded ASF/WMA decoder when a menu cue
// is requested. Its WebAssembly lives in the lazy module alongside the glue.
export async function decodeMenuAsf(bytes: Uint8Array): Promise<Blob> {
  const { channelData, sampleRate } = await decode(bytes);
  const frames = channelData[0]?.length ?? 0;
  const channels = channelData.length;
  if (!frames || !sampleRate) throw new Error("The menu cue contains no audio.");

  const stride = channels * 2;
  const dataBytes = stride * frames;
  const buffer = new ArrayBuffer(44 + dataBytes);
  const wav = new DataView(buffer);
  // RIFF, WAVE, fmt and data identifiers are written in byte order.
  wav.setUint32(0, 0x52494646);
  wav.setUint32(4, 36 + dataBytes, true);
  wav.setUint32(8, 0x57415645);
  wav.setUint32(12, 0x666d7420);
  wav.setUint32(16, 16, true);
  wav.setUint16(20, 1, true);
  wav.setUint16(22, channels, true);
  wav.setUint32(24, sampleRate, true);
  wav.setUint32(28, sampleRate * stride, true);
  wav.setUint16(32, stride, true);
  wav.setUint16(34, 16, true);
  wav.setUint32(36, 0x64617461);
  wav.setUint32(40, dataBytes, true);

  let pos = 44;
  for (let frame = 0; frame < frames; frame++) {
    for (const channel of channelData) {
      const pcm = Math.round(channel[frame]! * 32768);
      wav.setInt16(pos, Math.max(-32768, Math.min(32767, pcm)), true);
      pos += 2;
    }
  }
  return new Blob([buffer], { type: "audio/wav" });
}
