import { expect, test } from "bun:test";
import { INTRO, NO_INTRO, canSkip, introDone, introHolds, introStart, introStep, introStopped, tvShows, type IntroEvent, type IntroState } from "../../src/halo2/introState";

const run = (s: IntroState, ...events: IntroEvent[]) => events.reduce(introStep, s);

test("the race has a named limit, in seconds", () => {
  expect(INTRO.firstFrame).toBeGreaterThan(0);
  expect(INTRO.firstFrame).toBeLessThan(5);
});

test("while the race runs the TV is dark and the setup screen does not show", () => {
  const s = introStart(true);
  expect(tvShows(s)).toBe("dark");
  expect(introHolds(s)).toBe(true);
  expect(canSkip(s)).toBe(false);
  expect(introDone(s)).toBe(false);
});

test("a first frame in time plays the movie instead of the setup screen", () => {
  const s = run(introStart(true), "frame");
  expect(tvShows(s)).toBe("movie");
  // The limit passing after the movie started changes nothing.
  expect(run(s, "late")).toEqual(s);
});

test("a first frame too late: the setup screen, and the movie never comes in after", () => {
  const s = run(introStart(true), "late");
  expect(tvShows(s)).toBe("setup");
  expect(introStopped(s)).toBe(true);
  expect(run(s, "frame")).toEqual(s);
  expect(tvShows(run(s, "frame", "ready"))).toBe("setup");
});

test("a movie that fails to open runs today's flow", () => {
  const s = run(introStart(true), "failed");
  expect(tvShows(s)).toBe("setup");
  expect(introDone(s)).toBe(false);
  expect(introDone(run(s, "ready"))).toBe(true);
});

test("no movie (no intro, reduced motion): the game's picture arrives as soon as it is ready", () => {
  const s = introStart(false);
  expect(tvShows(s)).toBe("setup");
  expect(introHolds(s)).toBe(false);
  expect(introDone(s)).toBe(false);
  expect(introDone(run(s, "ready"))).toBe(true);
  expect(NO_INTRO).toEqual(s);
});

test("skipping is refused until loading is at 100%", () => {
  const playing = run(introStart(true), "frame");
  expect(canSkip(playing)).toBe(false);
  expect(run(playing, "skip")).toEqual(playing);
  const ready = run(playing, "ready");
  expect(canSkip(ready)).toBe(true);
  expect(introDone(ready)).toBe(false);
  const skipped = run(ready, "skip");
  expect(skipped.movie).toBe("over");
  expect(introDone(skipped)).toBe(true);
  expect(introStopped(skipped)).toBe(true);
});

test("ready before the end: the movie plays on until it ends or is skipped, then the game arrives", () => {
  const s = run(introStart(true), "frame", "ready");
  expect(tvShows(s)).toBe("movie");
  expect(introDone(s)).toBe(false);
  const ended = run(s, "ended");
  expect(introDone(ended)).toBe(true);
});

test("the end before ready: the setup screen returns until the game is ready", () => {
  const ended = run(introStart(true), "frame", "ended");
  expect(tvShows(ended)).toBe("setup");
  expect(introDone(ended)).toBe(false);
  expect(canSkip(ended)).toBe(false);
  expect(introDone(run(ended, "ready"))).toBe(true);
});

test("ready during the race: skip is allowed the moment the movie shows", () => {
  const s = run(introStart(true), "ready");
  expect(introDone(s)).toBe(false);
  expect(canSkip(run(s, "frame"))).toBe(true);
  expect(introDone(run(s, "late"))).toBe(true);
});

test("a movie that fails part way is over: the setup screen, or the game if ready", () => {
  const s = run(introStart(true), "frame", "failed");
  expect(tvShows(s)).toBe("setup");
  expect(introDone(run(s, "ready"))).toBe(true);
});

test("an event that changes nothing returns the same state", () => {
  const s = run(introStart(true), "frame", "ready");
  expect(introStep(s, "ready")).toBe(s);
});
