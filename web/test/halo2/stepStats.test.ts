import { describe, expect, test } from "bun:test";
import { STATS_EVERY_MS, StepStats, TRIPS } from "../../src/halo2/stepStats";

describe("stepStats", () => {
  test("a line every few seconds: wall against logical, rates, late frames and phases", () => {
    const s = new StepStats();
    const totals = (ms: number, frames: number) => ({ ticks: ms * 1e4, frames, phases: [0, ms * 1e5, 0, 0] });
    expect(s.take(0, totals(0, 0))).toBeNull();
    // 60 Hz frames for 5 s, one of them late by a whole frame; a present every other frame.
    let t = 0;
    for (let i = 0; i < 300; i++) {
      t += i === 100 ? 33.4 : 16.7;
      s.frame(t);
      s.step(2, 0.5);
      s.draw(i % 2 === 1, 1);
    }
    expect(s.take(STATS_EVERY_MS - 1, totals(4000, 150))).toBeNull();
    const line = s.take(STATS_EVERY_MS, totals(5000, 150))!;
    expect(line).toContain("5.0 s wall, 5.0 s logical (1.00x)");
    expect(line).toContain("30.0 presents/s, 30.0 between/s, 60.0 frames/s");
    expect(line).toContain("1 late, 0 capped");
    expect(line).toContain("step 2.00 (queued 0.00, slices 1.67, present 0.00, between 0.00), service 0.50, draw 1.00");
    // Counted again from there.
    expect(s.take(STATS_EVERY_MS * 2, totals(10000, 150))).toContain("0.0 presents/s");
  });

  test("the disc's reads a second, asked and reaching the page, when the worker counts them", () => {
    const s = new StepStats();
    const totals = (ms: number, disc?: number[]) => ({ ticks: ms * 1e4, frames: 0, phases: [0, 0, 0, 0], disc });
    expect(s.take(0, totals(0, [0, 0, 0, 0, 0]))).toBeNull();
    // 5 s: 410 reads asked, 10 of the page's, 5 MiB in 20 ms.
    const line = s.take(STATS_EVERY_MS, totals(5000, [410, 4e6, 10, 5 * 1024 * 1024, 20]))!;
    expect(line).toContain("; disc: 82.0 reads/s asked, 2.0 page reads/s (1024 KiB/s, 4.0 ms/s)");
    expect(s.take(STATS_EVERY_MS * 2, totals(10000))).not.toContain("disc:");
  });

  test("the runner's trips a second, busiest kind first, beside what ran in place", () => {
    const s = new StepStats();
    const totals = (ms: number, trips?: number[]) => ({ ticks: ms * 1e4, frames: 0, phases: [0, 0, 0, 0], trips });
    const zero = TRIPS.map(() => 0);
    expect(s.take(0, totals(0, zero))).toBeNull();
    const n = (counts: Partial<Record<(typeof TRIPS)[number], number>>) => TRIPS.map((name) => counts[name] ?? 0);
    // 5 s: 500 returns, 1000 host calls left to the runner, 50 starts; 9000 in place, 500 of them host calls; 250 callouts the runner routed in place; 50 slice ends.
    const line = s.take(STATS_EVERY_MS, totals(5000, n({ return: 500, "call-host": 1000, start: 50, direct: 9000, thunk: 500, callout: 250, preempt: 50 })))!;
    expect(line).toContain(
      "; trips: 310/s (call-host 200, return 100, start 10), in place 1800/s, host in place 100/s, callouts in place 50/s, slice ends 10/s",
    );
    expect(s.take(STATS_EVERY_MS * 2, totals(10000))).not.toContain("trips:");
  });
});
