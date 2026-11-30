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
