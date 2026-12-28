// An MP4 file out of what the browser's encoders give
// (docs/apps/studio-web/web-editor.md, "A film's video"): one H.264 track, and
// one of AAC or Opus. The index goes before the pictures and the sound, so the
// file plays from its start wherever it is put.

/** One encoded picture, or one packet of sound, in the order it was given. */
export interface Sample {
  bytes: Uint8Array;
  /** When it is shown, in the units of its track. */
  at: number;
  /** How long it lasts, in the same. */
  long: number;
  key: boolean;
}

export interface Colour { primaries: number; transfer: number; matrix: number; full: boolean }

export interface VideoTrack {
  width: number;
  height: number;
  /** Units a second. */
  scale: number;
  /** The `avcC` record. */
  config: Uint8Array;
  colour?: Colour;
  samples: Sample[];
}

export interface AudioTrack {
  codec: "aac" | "opus";
  channels: number;
  rate: number;
  /** The `AudioSpecificConfig` of AAC, or Opus's own header where there is one. */
  config?: Uint8Array;
  samples: Sample[];
}

/** 32 bits is all an offset in the index has. */
const MOST = 0xffff_ffff;
/** What Opus runs in with, in samples, when the encoder does not say. */
const OPUS_SKIP = 312;
/** What the times of the whole film are in. */
const SCALE = 1000;

const u8 = (...v: number[]) => Uint8Array.from(v);
const u16 = (...v: number[]) => u8(...v.flatMap((n) => [(n >>> 8) & 255, n & 255]));
const u32 = (...v: number[]) => u8(...v.flatMap((n) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255]));
const letters = (s: string) => Uint8Array.from(s, (c) => c.charCodeAt(0));

function joined(parts: readonly Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

function box(kind: string, ...parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const body = joined(parts);
  return joined([u32(body.length + 8), letters(kind), body]);
}

const full = (kind: string, version: number, flags: number, ...parts: Uint8Array[]) => box(kind, u32(((version << 24) | flags) >>> 0), ...parts);

/** A list whose neighbours are often alike, as its counts and values. */
function runs(values: readonly number[]): [number, number][] {
  const out: [number, number][] = [];
  for (const v of values) {
    const last = out.at(-1);
    if (last && last[1] === v) last[0] += 1;
    else out.push([1, v]);
  }
  return out;
}

const MATRIX = u32(0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000);

/** A part of an MPEG-4 descriptor: its length is in one byte, as all here fit. */
const descriptor = (tag: number, ...parts: Uint8Array[]) => {
  const body = joined(parts);
  if (body.length > 127) throw new Error("The sound's description is longer than an MP4's place for it.");
  return joined([u8(tag, body.length), body]);
};

function videoEntry(v: VideoTrack): Uint8Array {
  const c = v.colour;
  const colour = c ? [box("colr", letters("nclx"), u16(c.primaries, c.transfer, c.matrix), u8(c.full ? 128 : 0))] : [];
  return box("avc1", new Uint8Array(6), u16(1), new Uint8Array(16), u16(v.width, v.height), u32(0x480000, 0x480000, 0), u16(1), new Uint8Array(32), u16(24, 0xffff), box("avcC", v.config), ...colour);
}

function opusConfig(a: AudioTrack): Uint8Array {
  const head = a.config && a.config.length >= 19 && String.fromCharCode(...a.config.subarray(0, 8)) === "OpusHead" ? a.config : null;
  const skip = head ? head[10]! | (head[11]! << 8) : OPUS_SKIP;
  return box("dOps", u8(0, a.channels), u16(skip), u32(a.rate), u16(0), u8(0));
}

function audioEntry(a: AudioTrack): Uint8Array {
  const head = [new Uint8Array(6), u16(1), new Uint8Array(8), u16(a.channels, 16), u32(0), u32((a.rate << 16) >>> 0)];
  if (a.codec === "opus") return box("Opus", ...head, opusConfig(a));
  if (!a.config) throw new Error("The browser gave its sound without saying how it is to be read.");
  const seconds = a.samples.reduce((n, s) => n + s.long, 0) / a.rate;
  const bits = seconds > 0 ? Math.round((a.samples.reduce((n, s) => n + s.bytes.length, 0) * 8) / seconds) : 0;
  const config = descriptor(4, u8(0x40, 0x15, 0, 0, 0), u32(bits, bits), descriptor(5, a.config));
  return box("mp4a", ...head, full("esds", 0, 0, descriptor(3, u16(0), u8(0), config, descriptor(6, u8(2)))));
}

interface Track { id: number; scale: number; samples: Sample[]; entry: Uint8Array; kind: "vide" | "soun"; width: number; height: number }

/** Neighbouring samples that lie together in the file. */
interface Chunk { track: number; samples: Sample[]; bytes: number }

/** The samples of each second beside each other, so a player need not jump. */
function chunks(tracks: readonly Track[]): Chunk[] {
  const next = tracks.map(() => 0);
  const out: Chunk[] = [];
  for (let second = 1; tracks.some((t, i) => next[i]! < t.samples.length); second += 1) {
    tracks.forEach((t, i) => {
      const from = next[i]!;
      let to = from;
      while (to < t.samples.length && t.samples[to]!.at < second * t.scale) to += 1;
      if (to === from) return;
      next[i] = to;
      const samples = t.samples.slice(from, to);
      out.push({ track: i, samples, bytes: samples.reduce((n, s) => n + s.bytes.length, 0) });
    });
  }
  return out;
}

function trak(t: Track, own: readonly { count: number; at: number }[]): Uint8Array {
  const long = t.samples.reduce((n, s) => n + s.long, 0);
  const inFilm = Math.round((long * SCALE) / t.scale);
  // When each is decoded: they come in that order, which is not always the
  // order they are shown in.
  let clock = 0;
  const late = t.samples.map((s) => {
    const by = s.at - clock;
    clock += s.long;
    return by;
  });
  const first = late.reduce((least, by) => Math.min(least, by), 0);
  const shown = late.map((by) => by - first);
  const table = [
    full("stsd", 0, 0, u32(1), t.entry),
    full("stts", 0, 0, ...counted(runs(t.samples.map((s) => s.long)))),
    ...(shown.some((by) => by !== 0) ? [full("ctts", 0, 0, ...counted(runs(shown)))] : []),
    ...(t.samples.every((s) => s.key) ? [] : [keys(t.samples)]),
    full("stsc", 0, 0, ...stsc(own.map((c) => c.count))),
    full("stsz", 0, 0, u32(0, t.samples.length), numbers(t.samples.map((s) => s.bytes.length))),
    full("stco", 0, 0, u32(own.length), numbers(own.map((c) => c.at))),
  ];
  const head = t.kind === "vide" ? full("vmhd", 0, 1, new Uint8Array(8)) : full("smhd", 0, 0, new Uint8Array(4));
  const volume = t.kind === "soun" ? 0x100 : 0;
  return box(
    "trak",
    full("tkhd", 0, 3, u32(0, 0, t.id, 0, inFilm, 0, 0), u16(0, 0, volume, 0), MATRIX, u32(t.width << 16, t.height << 16)),
    ...(first < 0 ? [box("edts", full("elst", 0, 0, u32(1, inFilm, -first, 0x10000)))] : []),
    box(
      "mdia",
      full("mdhd", 0, 0, u32(0, 0, t.scale, long), u16(0x55c4, 0)),
      full("hdlr", 0, 0, u32(0), letters(t.kind), new Uint8Array(12), letters(t.kind === "vide" ? "Pictures\0" : "Sound\0")),
      box("minf", head, box("dinf", full("dref", 0, 0, u32(1), full("url ", 0, 1))), box("stbl", ...table)),
    ),
  );
}

function numbers(values: readonly number[]): Uint8Array {
  const out = new Uint8Array(values.length * 4);
  const view = new DataView(out.buffer);
  values.forEach((v, i) => view.setUint32(i * 4, v));
  return out;
}

const counted = (of: [number, number][]) => [u32(of.length), numbers(of.flat())];

function keys(samples: readonly Sample[]): Uint8Array {
  const at = samples.flatMap((s, i) => (s.key ? [i + 1] : []));
  return full("stss", 0, 0, u32(at.length), numbers(at));
}

/** From which chunk on each has how many samples. */
function stsc(counts: readonly number[]): Uint8Array[] {
  let chunk = 1;
  const rows = runs(counts).map(([many, count]) => {
    const row = [chunk, count, 1];
    chunk += many;
    return row;
  });
  return [u32(rows.length), numbers(rows.flat())];
}

/** The whole file, in parts for a Blob to hold. */
export function mp4(video: VideoTrack, audio: AudioTrack | null): Uint8Array<ArrayBuffer>[] {
  if (video.samples.length === 0) throw new Error("The browser's encoder gave no pictures.");
  const tracks: Track[] = [{ id: 1, scale: video.scale, samples: video.samples, entry: videoEntry(video), kind: "vide", width: video.width, height: video.height }];
  if (audio && audio.samples.length > 0) tracks.push({ id: 2, scale: audio.rate, samples: audio.samples, entry: audioEntry(audio), kind: "soun", width: 0, height: 0 });
  const laid = chunks(tracks);
  const long = Math.max(...tracks.map((t) => Math.round((t.samples.reduce((n, s) => n + s.long, 0) * SCALE) / t.scale)));

  const index = (start: number) => {
    const own: { count: number; at: number }[][] = tracks.map(() => []);
    let at = start;
    for (const c of laid) {
      own[c.track]!.push({ count: c.samples.length, at });
      at += c.bytes;
    }
    const head = full("mvhd", 0, 0, u32(0, 0, SCALE, long, 0x10000), u16(0x100, 0), u32(0, 0), MATRIX, new Uint8Array(24), u32(tracks.length + 1));
    return box("moov", head, ...tracks.map((t, i) => trak(t, own[i]!)));
  };

  const kind = box("ftyp", letters("isom"), u32(0x200), letters("isomiso2avc1mp41"));
  // The index is as long wherever the pictures begin.
  const start = kind.length + index(0).length + 8;
  const all = laid.reduce((n, c) => n + c.bytes, 0);
  if (start + all > MOST) throw new Error("The video is over 4 GB, which is more than its file can hold. Make it smaller or shorter.");
  return [kind, index(start), joined([u32(all + 8), letters("mdat")]), ...laid.map((c) => joined(c.samples.map((s) => s.bytes)))];
}
