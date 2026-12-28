import { expect, test } from "bun:test";
import { colour, kinds } from "../../src/halo2/studio/filmCodec";
import { mp4, type Sample } from "../../src/halo2/studio/mp4";

const read = (parts: Uint8Array[]) => new Uint8Array(parts.flatMap((p) => [...p]));

/** The boxes of `bytes` from `from`: each kind, and where its inside is. */
function boxes(bytes: Uint8Array, from = 0, to = bytes.length) {
  const view = new DataView(bytes.buffer);
  const out: { kind: string; from: number; to: number }[] = [];
  for (let at = from; at < to; ) {
    const long = view.getUint32(at);
    out.push({ kind: String.fromCharCode(...bytes.subarray(at + 4, at + 8)), from: at + 8, to: at + long });
    at += long;
  }
  return out;
}

function find(bytes: Uint8Array, path: string[], track = 0) {
  let [from, to] = [0, bytes.length];
  for (const kind of path) {
    const all = boxes(bytes, from, to).filter((b) => b.kind === kind);
    const hit = all[kind === "trak" ? track : 0];
    if (!hit) throw new Error(`no ${kind}`);
    [from, to] = [hit.from, hit.to];
  }
  return { from, to };
}

const picture = (n: number, at = n): Sample => ({ bytes: new Uint8Array(10 + n).fill(n + 1), at: at * 500, long: 500, key: n === 0 });
const sound = (n: number): Sample => ({ bytes: new Uint8Array(5).fill(100 + n), at: n * 1024, long: 1024, key: true });
const video = (samples: Sample[]) => ({ width: 64, height: 32, scale: 1000, config: Uint8Array.of(1, 2, 3), samples });

test("every picture and every sound is where the index says", () => {
  const pictures = [0, 1, 2, 3, 4].map((n) => picture(n));
  const sounds = Array.from({ length: 100 }, (_, n) => sound(n));
  const file = read(mp4(video(pictures), { codec: "aac", channels: 2, rate: 48_000, config: Uint8Array.of(0x11, 0x90), samples: sounds }));
  expect(boxes(file).map((b) => b.kind)).toEqual(["ftyp", "moov", "mdat"]);
  const view = new DataView(file.buffer);
  for (const [track, samples] of [[0, pictures], [1, sounds]] as const) {
    const table = (kind: string) => find(file, ["moov", "trak", "mdia", "minf", "stbl", kind], track).from + 4;
    const [stco, stsc, stsz] = [table("stco"), table("stsc"), table("stsz")];
    const rows = Array.from({ length: view.getUint32(stsc) }, (_, i) => [view.getUint32(stsc + 4 + i * 12), view.getUint32(stsc + 8 + i * 12)] as const);
    let n = 0;
    for (let chunk = 1; chunk <= view.getUint32(stco); chunk += 1) {
      let at = view.getUint32(stco + chunk * 4);
      const count = rows.filter(([first]) => first <= chunk).at(-1)![1];
      for (let i = 0; i < count; i += 1, n += 1) {
        const long = view.getUint32(stsz + 8 + n * 4);
        expect([...file.subarray(at, at + long)]).toEqual([...samples[n]!.bytes]);
        at += long;
      }
    }
    expect(n).toBe(samples.length);
  }
});

test("pictures that are shown out of their order say so", () => {
  // Shown first, third, second, as an encoder that looks ahead gives them.
  const file = read(mp4(video([picture(0, 0), picture(1, 2), picture(2, 1)]), null));
  const view = new DataView(file.buffer);
  const elst = find(file, ["moov", "trak", "edts", "elst"]).from;
  expect(view.getUint32(elst + 12)).toBe(500);
  const ctts = find(file, ["moov", "trak", "mdia", "minf", "stbl", "ctts"]).from;
  expect([12, 20, 28].map((at) => view.getUint32(ctts + at))).toEqual([500, 1000, 0]);
});

test("a video without pictures is refused", () => {
  expect(() => mp4(video([]), null)).toThrow("no pictures");
});

test("the level of H.264 is the least that takes the size", () => {
  expect(kinds({ width: 1920, height: 1080, fps: 30 })[0]).toBe("avc1.640028");
  expect(kinds({ width: 1920, height: 1080, fps: 60 })[0]).toBe("avc1.64002a");
  expect(kinds({ width: 3840, height: 2160, fps: 60 })[0]).toBe("avc1.640034");
  expect(kinds({ width: 9000, height: 9000, fps: 60 })).toEqual([]);
});

test("colours the encoder does not name are left to the player", () => {
  expect(colour(undefined)).toBeUndefined();
  expect(colour({ primaries: "bt709", transfer: "bt709", matrix: "bt709", fullRange: false })).toEqual({ primaries: 1, transfer: 1, matrix: 1, full: false });
});
