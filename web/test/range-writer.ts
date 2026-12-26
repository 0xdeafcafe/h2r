// The range coder's writing half, for tests: what
// crates/live/live-proto/src/pack/v8/range.rs does, so a test can build a
// packet out of the symbols it wants read back.

const PRIOR = [16, 3, 3, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1];

class Counts {
  private counts = PRIOR.slice();
  private ends: number[] = [];
  private seen = 0;
  constructor() { this.rebuild(); }
  private rebuild(): void {
    const total = this.counts.reduce((a, b) => a + b, 0);
    let mass = 0;
    this.ends = this.counts.map(c => (mass += 1 + Math.floor(c * 4080 / total)));
    const peak = this.counts.indexOf(Math.max(...this.counts));
    for (let i = peak; i < 16; i++) this.ends[i]! += 4096 - mass;
  }
  /** Symbol `s`'s interval, then counts it. */
  take(s: number): [number, number] {
    const start = s === 0 ? 0 : this.ends[s - 1]!, width = this.ends[s]! - start;
    this.counts[s]!++;
    const n = ++this.seen;
    if (n % 128 === 0 || (n < 128 && (n & (n - 1)) === 0)) {
      if (this.counts.reduce((a, b) => a + b, 0) >= 2048) this.counts = this.counts.map(c => (c + 1) >> 1);
      this.rebuild();
    }
    return [start, width];
  }
}

export class RangeWriter {
  private out: number[] = [];
  private low = 0;
  private range = 0xffffffff;
  private cache = 0;
  private pending = 1;
  private readonly binary = new Map<number, number>();
  private readonly integers = new Map<number, Counts>();

  private shift(): void {
    const l = this.low % 2 ** 32, carry = Math.floor(this.low / 2 ** 32);
    if (l < 0xff000000 || carry) {
      this.out.push((this.cache + carry) & 255);
      for (; this.pending > 1; this.pending--) this.out.push((255 + carry) & 255);
      this.pending = 0;
      this.cache = l >>> 24;
    }
    this.pending++;
    this.low = (l << 8) >>> 0;
  }

  private advance(start: number, width: number): void {
    const unit = this.range >>> 12;
    this.low += unit * start;
    this.range = unit * width;
    while (this.range < 2 ** 24) { this.range *= 256; this.shift(); }
  }

  bit(ctx: number, one: boolean): void {
    const p = this.binary.get(ctx) ?? 2048;
    this.advance(one ? p : 0, one ? 4096 - p : p);
    this.binary.set(ctx, one ? Math.max(1, p - Math.ceil(p / 32)) : Math.min(4095, p + Math.ceil((4096 - p) / 32)));
  }

  private uniform(bits: number, v: number): void { this.advance(v << (12 - bits), 1 << (12 - bits)); }

  /** An integer below 1024. */
  uint(ctx: number, v: number): void {
    if (v >= 1024) throw new Error("not needed by a test");
    let model = this.integers.get(ctx >> 5);
    if (!model) this.integers.set(ctx >> 5, model = new Counts());
    const k = 31 - Math.clz32(v);
    this.advance(...model.take(v < 8 ? v : 5 + k));
    if (v >= 8) this.uniform(k, v - (1 << k));
  }

  literal(v: number): void { this.uniform(8, v); }

  signed(ctx: number, v: number): void { this.uint(ctx, v >= 0 ? 2 * v : -2 * v - 1); }

  finish(): Uint8Array {
    for (let i = 0; i < 5; i++) this.shift();
    return Uint8Array.from(this.out);
  }

  /** A new payload with the models as they are, as a key's deltas follow it. */
  restart(): void {
    this.out = [];
    this.low = this.cache = 0;
    this.range = 0xffffffff;
    this.pending = 1;
  }
}

/** An unsigned LEB128. */
export function leb(n: number): number[] {
  const out: number[] = [];
  while (n >= 128) { out.push((n & 127) | 128); n = Math.floor(n / 128); }
  return [...out, n];
}
