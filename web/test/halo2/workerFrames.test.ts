import { expect, test } from "bun:test";
import { frameClock } from "../../src/halo2/workerFrames";

test("frameClock parks the frame while hidden and runs it when the page shows", () => {
  const queued: ((t: number) => void)[] = [];
  const clock = frameClock({ requestAnimationFrame: (f) => queued.push(f) });
  let ran = 0;
  clock.next(() => ran++);
  expect(queued.length).toBe(1);
  queued.shift()!(0);
  clock.visible(false);
  clock.next(() => ran++);
  expect(queued.length).toBe(0); // nothing drawn while hidden
  clock.visible(true);
  expect(queued.length).toBe(1);
  queued.shift()!(0);
  expect(ran).toBe(2);
});

test("frameClock's soon runs the frame as the next task, without waiting for the display, and parks it while hidden", async () => {
  const queued: ((t: number) => void)[] = [];
  const clock = frameClock({ requestAnimationFrame: (f) => queued.push(f) });
  let ran = 0;
  clock.soon(() => ran++);
  expect(queued.length).toBe(0); // not an animation frame
  await new Promise((r) => setTimeout(r, 0));
  expect(ran).toBe(1);
  clock.visible(false);
  clock.soon(() => ran++);
  await new Promise((r) => setTimeout(r, 0));
  expect(ran).toBe(1); // parked while hidden
  clock.visible(true);
  queued.shift()!(0); // shown again: it waits for the display
  expect(ran).toBe(2);
});
