import { expect, test } from "bun:test";
import { bindAgent, type AgentRuntime } from "../../src/halo2/agentLink";
import { FOLDER_HANDLES, EXTRA_KINDS, extraHandle } from "../../src/halo2/extraDiscs";
import { GameCalls, PLAY_MAP, cannotPlay, pageLink, playFailure, playOptions, type Answer } from "../../src/halo2/studioPlay";

test("a level's start is the runtime's options, and a bad word is refused here", () => {
  expect(playOptions({ stem: "lockout" })).toBe("play=lockout agent=1");
  expect(playOptions({ stem: "lockout", variant: "king", score: 5, timeLimit: 600, hold: true })).toBe("play=lockout agent=1 variant=king time_limit=600 score=5 hold=1");
  expect(playOptions({ stem: "03a_oldmombasa", difficulty: "heroic" })).toBe("play=03a_oldmombasa agent=1 difficulty=heroic");
  expect(playOptions({ stem: "lockout", variant: "slayer", bots: 7, skill: "heroic" })).toMatch(/^play=lockout agent=1 variant=slayer bots=7 skill=heroic live_seed=[0-9a-f]{64}$/);
  expect(playOptions({ stem: "lockout", forge: true })).toBe("play=lockout agent=1 forge=1");
  for (const stem of ["", "maps/lockout", "lockout.map", "a live=https://x"]) expect(() => playOptions({ stem })).toThrow();
  expect(() => playOptions({ stem: "lockout", variant: "king live=https://x" })).toThrow();
  expect(() => playOptions({ stem: "lockout", score: 1.5 })).toThrow();
});

test("the level's file has a handle of its own", () => {
  expect(PLAY_MAP).toBeGreaterThan(Math.max(1, ...EXTRA_KINDS.map(extraHandle)));
  expect(PLAY_MAP).toBeLessThan(FOLDER_HANDLES);
});

/** A game that answers each line with what it was asked, and the page's calls to it. */
function joined() {
  const lines: string[] = [];
  const due: string[] = [];
  const rt: AgentRuntime = {
    open: (id) => { lines.push(`open ${id}`); },
    line: (id, line) => {
      const q = JSON.parse(line) as { id?: number; method: string };
      lines.push(q.method);
      if (q.id === undefined) return;
      const answer = q.method === "sim.bad" ? { error: { code: 1, message: "no such thing" } } : { result: { asked: q.method } };
      due.push(`${id} ${JSON.stringify({ jsonrpc: "2.0", id: q.id, ...answer })}\n`);
    },
    close: () => {},
    serve: () => due.splice(0).join(""),
  };
  const calls: GameCalls = new GameCalls((text) => worker.take(text));
  const worker = pageLink((text) => calls.take(text));
  return { lines, calls, boot: () => bindAgent(worker.link, rt, () => {}) };
}

test("calls made before the game is up go once it is, after the claim, and each hears its own answer", () => {
  const { lines, calls, boot } = joined();
  const got: Answer[] = [];
  calls.call("sim.mount", { mounted: false }, (a) => got.push(a));
  calls.call("sim.bad", null, (a) => got.push(a));
  expect(lines).toEqual([]);
  boot();
  expect(lines).toEqual(["open 1", "session.claim", "sim.mount", "sim.bad"]);
  expect(got).toEqual([{ ok: true, result: { asked: "sim.mount" } }, { ok: false, why: "no such thing" }]);
});

test("a game that stops answers whoever waits", () => {
  const { calls } = joined();
  const got: Answer[] = [];
  calls.call("sim.state", {}, (a) => got.push(a));
  calls.end("the game stopped");
  calls.end("again");
  expect(got).toEqual([{ ok: false, why: "the game stopped" }]);
});

test("a browser that cannot play says why, and one that does not say its memory may try", () => {
  expect(cannotPlay({})).toContain("WebGPU");
  expect(cannotPlay({ gpu: {}, deviceMemory: 2 })).toContain("2 GB");
  expect(cannotPlay({ gpu: {}, deviceMemory: 8 })).toBeNull();
  expect(cannotPlay({ gpu: {} })).toBeNull();
});

test("running out of memory is said in words, and anything else as it is", () => {
  expect(playFailure("WebAssembly.Memory(): could not allocate memory")).toContain("not enough memory");
  expect(playFailure("play mine: this map is not a level")).toBe("play mine: this map is not a level");
});
