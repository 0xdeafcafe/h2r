// When the room's launch show plays, and what follows a failed boot
// (docs/apps/h2-web/web-play.md, "A disc that broke"; web-intro.md). Pure,
// so web/test/halo2/bootFlow.test.ts covers it without a browser; Home.tsx
// asks it.
//
// The launch (the TV's launcher's black, then the intro movie) waits for
// the runtime to take the boot: LiftedGame's `run` stage, the worker's
// "Booted the machine" once h2rt_init has returned 0. A boot the runtime
// refuses fails on the CD player with no launch before it. A disc whose
// last boot broke, tried again, has no launch show at all: the CD player's
// install stays on the TV until the game's own picture takes it. A failure
// before the picture ends the launch and cuts the movie.

/** How far the game has come up, for the room's setup screen (Home.tsx):
 * fetching the runtime and the lifter, lifting default.xbe, booting the
 * machine (`boot`: the module compiled, h2rt_init under way; `run`: the
 * runtime took the boot), and its first picture. */
export type GameStage = "fetch" | "lift" | "boot" | "run" | "picture";

/** The stage a worker's log line starts. */
export function stageOf(line: string): GameStage | null {
  if (line.startsWith("Loaded the runtime")) return "lift";
  if (line.startsWith("Compiled the lifted module")) return "boot";
  if (line.startsWith("Booted the machine")) return "run";
  return null;
}

/** Whether the intro movie is wanted as play starts: the live room, motion
 * allowed, an intro on the disc, and not a retry of a disc whose last boot
 * broke (`retry`). */
export function introWanted(o: { room: boolean; reducedMotion: boolean; hasIntro: boolean; retry: boolean }): boolean {
  return o.room && !o.reducedMotion && o.hasIntro && !o.retry;
}

/** Whether the game launches (the TV leaves the CD player for the
 * launcher's black, the intro races, the picture may arrive): the CD
 * player seen, the runtime past h2rt_init (`run`) or the game's picture in,
 * and no failure before the picture. A retry launches only with the
 * picture. */
export function launches(o: { opened: boolean; cdSeen: boolean; stage: GameStage | null; failed: boolean; retry: boolean }): boolean {
  if (!o.opened || !o.cdSeen) return false;
  if (o.stage === "picture") return true;
  return o.stage === "run" && !o.retry && !o.failed;
}

/** Whether a failure is the visitor's to leave: it has failed and its
 * message is not (or no longer) on the TV. OK on the message, B, Escape, a
 * click or a tap then go Back to the room, as Escape always did. */
export function failureLeaves(o: { failed: boolean; asking: boolean; inRoom: boolean }): boolean {
  return o.failed && !o.asking && !o.inRoom;
}

/** TellUser's first line for a failure, by the install step it came at and,
 * for the start, whether the game had a picture yet. Only a failed read or
 * build says the disc can't start or the game couldn't be built; a refused
 * boot or a trap while running says Halo 2 failed to start or stopped. */
export function failureHead(step: "read" | "download" | "build" | "start" | `import:${string}`, pictured: boolean): string {
  if (step.startsWith("import:")) return "Halo 2 failed to start during an import.";
  if (step === "read") return "Halo 2 can't start from this disc.";
  if (step === "start") return pictured ? "Halo 2 stopped." : "Halo 2 failed to start.";
  return "Halo 2 couldn't be built for this browser.";
}
