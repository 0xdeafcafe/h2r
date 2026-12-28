// Writes a film's video beside the page (docs/apps/studio-web/web-editor.md,
// "A film's video"): Studio's pictures and mixed sound go through the browser's
// own encoders and into an MP4. Nothing of it leaves this worker but the file.

import { colour, kinds, RATE, type FilmAsk } from "./filmCodec";
import { mp4, type AudioTrack, type Sample, type VideoTrack } from "./mp4";

const scope = self as unknown as DedicatedWorkerGlobalScope;

/** Pictures the encoder holds before the next is asked for: each is some
 * megabytes. */
const HELD = 2;
/** A picture that stands by itself comes this often, in seconds. */
const KEYS = 2;
/** Sample frames given to the sound's encoder at once. */
const PIECE = 4_800;
const SOUND_BITS = 192_000;

let film: Film | null = null;

class Film {
  private video: VideoTrack;
  private audio: AudioTrack | null = null;
  private encoder: VideoEncoder;
  private broke: Error | null = null;

  private constructor(private ask: FilmAsk, config: VideoEncoderConfig) {
    this.video = { width: ask.width, height: ask.height, scale: 1_000_000, config: new Uint8Array(), samples: [] };
    this.encoder = new VideoEncoder({
      output: (chunk, said) => this.picture(chunk, said),
      error: (e) => { this.broke = e; },
    });
    this.encoder.configure(config);
  }

  static async open(ask: FilmAsk, sound: Float32Array | null): Promise<Film> {
    if (typeof VideoEncoder === "undefined") throw new Error("This browser cannot encode a video. Chrome, Edge and Safari can");
    let found: VideoEncoderConfig | null = null;
    for (const codec of kinds(ask)) {
      const config: VideoEncoderConfig = { codec, width: ask.width, height: ask.height, framerate: ask.fps, bitrate: ask.bitrate, avc: { format: "avc" } };
      if ((await VideoEncoder.isConfigSupported(config).catch(() => null))?.supported) {
        found = config;
        break;
      }
    }
    if (!found) throw new Error(`This browser has no H.264 encoder for ${ask.width} by ${ask.height} at ${ask.fps} frames a second. Pick a smaller size`);
    const film = new Film(ask, found);
    if (sound) film.audio = await encodeSound(sound);
    return film;
  }

  private picture(chunk: EncodedVideoChunk, said?: EncodedVideoChunkMetadata) {
    const config = said?.decoderConfig;
    if (config?.description) {
      this.video.config = bytesOf(config.description as BufferSource);
      this.video.colour = colour(config.colorSpace);
    }
    this.video.samples.push(sample(chunk, 1, 1_000_000 / this.ask.fps));
  }

  async frame(n: number, pixels: Uint8Array<ArrayBuffer>) {
    const { width, height, fps } = this.ask;
    if (pixels.length !== width * height * 4) throw new Error("A picture of the film came in part");
    const micro = (at: number) => Math.round((at * 1_000_000) / fps);
    const picture = new VideoFrame(pixels, { format: "RGBX", codedWidth: width, codedHeight: height, timestamp: micro(n), duration: micro(n + 1) - micro(n) });
    this.encoder.encode(picture, { keyFrame: n % (KEYS * fps) === 0 });
    picture.close();
    while (this.encoder.encodeQueueSize > HELD && !this.broke) await dequeued(this.encoder);
    if (this.broke) throw this.broke;
  }

  async end(): Promise<Blob> {
    await this.encoder.flush();
    if (this.broke) throw this.broke;
    this.encoder.close();
    if (this.video.config.length === 0) throw new Error("The browser gave its pictures without saying how they are to be read");
    return new Blob(mp4(this.video, this.audio), { type: "video/mp4" });
  }
}

const dequeued = (encoder: VideoEncoder) => new Promise<void>((ok) => encoder.addEventListener("dequeue", () => ok(), { once: true }));

const bytesOf = (from: BufferSource) => (ArrayBuffer.isView(from) ? new Uint8Array(from.buffer, from.byteOffset, from.byteLength).slice() : new Uint8Array(from).slice());

/** `chunk`, with its times in units of `each` microseconds. */
function sample(chunk: EncodedVideoChunk | EncodedAudioChunk, each: number, long: number): Sample {
  const bytes = new Uint8Array(chunk.byteLength);
  chunk.copyTo(bytes);
  const at = Math.round(chunk.timestamp / each);
  const to = Math.round((chunk.timestamp + (chunk.duration ?? long)) / each);
  return { bytes, at, long: to - at, key: chunk.type === "key" };
}

/** The mixed sound, left and right by turns, as AAC, or as Opus where the
 * browser makes no AAC. */
async function encodeSound(sound: Float32Array): Promise<AudioTrack> {
  if (typeof AudioEncoder === "undefined") throw new Error("This browser cannot encode sound. Turn off Voices, sounds and music to make the video without");
  const configs: [AudioTrack["codec"], AudioEncoderConfig][] = [
    ["aac", { codec: "mp4a.40.2", sampleRate: RATE, numberOfChannels: 2, bitrate: SOUND_BITS }],
    ["opus", { codec: "opus", sampleRate: RATE, numberOfChannels: 2, bitrate: SOUND_BITS }],
  ];
  for (const [codec, config] of configs) {
    if (!(await AudioEncoder.isConfigSupported(config).catch(() => null))?.supported) continue;
    const track: AudioTrack = { codec, channels: 2, rate: RATE, samples: [] };
    let broke: Error | null = null;
    const encoder = new AudioEncoder({
      output: (chunk, said) => {
        if (said?.decoderConfig?.description) track.config = bytesOf(said.decoderConfig.description as BufferSource);
        track.samples.push(sample(chunk, 1_000_000 / RATE, 0));
      },
      error: (e) => { broke = e; },
    });
    encoder.configure(config);
    for (let at = 0; at * 2 < sound.length; at += PIECE) {
      const data = sound.slice(at * 2, (at + PIECE) * 2);
      const piece = new AudioData({ format: "f32", sampleRate: RATE, numberOfFrames: data.length / 2, numberOfChannels: 2, timestamp: Math.round((at * 1_000_000) / RATE), data });
      encoder.encode(piece);
      piece.close();
    }
    await encoder.flush();
    if (broke) throw broke;
    encoder.close();
    return track;
  }
  throw new Error("This browser has no encoder for sound. Turn off Voices, sounds and music to make the video without");
}

/** One after another, as they came. */
let turn: Promise<void> = Promise.resolve();
const failed = (e: unknown) => scope.postMessage({ kind: "failed", why: (e as Error | null)?.message ?? String(e) });

async function heard(data: { kind: "start"; ask: FilmAsk; sound: Float32Array | null } | { kind: "frame"; n: number; pixels: Uint8Array<ArrayBuffer> } | { kind: "end" }) {
  if (data.kind === "start") {
    film = await Film.open(data.ask, data.sound);
    scope.postMessage({ kind: "ready" });
    return;
  }
  if (!film) return;
  if (data.kind === "frame") {
    await film.frame(data.n, data.pixels);
    scope.postMessage({ kind: "took", n: data.n });
    return;
  }
  const file = await film.end();
  film = null;
  scope.postMessage({ kind: "done", file });
}

scope.onmessage = ({ data }) => {
  turn = turn.then(() => heard(data)).catch((e) => {
    film = null;
    failed(e);
  });
};
