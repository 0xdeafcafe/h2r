import { beforeEach, describe, expect, test } from "bun:test";
import {
  applyAccountsSnapshot, applyEvent, applyEvents, applyGameSnapshot, applyPresenceSnapshot, endedGames, initialState,
  liveGames, playerStats, seedTail, standings, teamStandings, TAIL_LIMIT,
} from "../src/state/reducer";
import { ev, resetPos } from "./helpers";

const A = "0009000000000001", B = "0009000000000002";

function seeded() {
  const s = initialState();
  applyEvents(s, [
    ev("AccountCreated", `account-${A}`, { xuid: A, gamertag: "Mochi" }),
    ev("AccountCreated", `account-${B}`, { xuid: B, gamertag: "Noodle" }),
    ev("SignedIn", `presence-${A}`, { xuid: A, state: "online" }, "2026-11-15T20:01:00.000Z"),
    ev("GameStarted", "game-g1", {
      game_id: "g1", map: "teacup", mode: "multiplayer", variant: "Rumble", team_play: false, score_limit: 10,
      players: [
        { index: 0, name: "Mochi", xuid: A, team: 0 },
        { index: 1, name: "Noodle", xuid: B, team: 1 },
        { index: 2, name: "Guest", team: 2 },
      ],
    }),
    ev("PresenceChanged", `presence-${A}`, { xuid: A, state: "playing", game_id: "g1" }, "2026-11-15T20:02:00.000Z"),
  ]);
  return s;
}

beforeEach(resetPos);

describe("reducer", () => {
  test("accounts and presence", () => {
    const s = seeded();
    expect(Object.keys(s.accounts)).toHaveLength(2);
    const a = s.accounts[A]!;
    expect(a.online).toBe(true);
    expect(a.presence?.game_id).toBe("g1");
    // since stays at sign-in time across PresenceChanged
    expect(a.presence?.since).toBe("2026-11-15T20:01:00.000Z");
    applyEvent(s, ev("PresenceExpired", `presence-${A}`, { xuid: A }));
    expect(s.accounts[A]!.online).toBe(false);
    expect(s.accounts[A]!.presence).toBeNull();
    expect(s.accounts[B]!.online).toBe(false);
  });

  test("presence for an unseen account creates a placeholder", () => {
    const s = initialState();
    applyEvent(s, ev("SignedIn", "presence-x", { xuid: "0009ffffffffffff", state: "online" }));
    expect(s.accounts["0009ffffffffffff"]!.online).toBe(true);
  });

  test("ignores events at or below the current position (resume duplicates)", () => {
    const s = seeded();
    const before = s.eventCount;
    const dup = { ...s.tail[s.tail.length - 1]! };
    expect(applyEvent(s, dup)).toBe(false);
    expect(s.eventCount).toBe(before);
  });

  test("kills, scores, and game end", () => {
    const s = seeded();
    applyEvents(s, [
      ev("PlayerKilled", "game-g1", { tick: 300, victim: 1, killer: 0, weapon: "rifle", kind: "kill" }),
      ev("ScoreChanged", "game-g1", { tick: 300, players: [{ index: 0, score: 1, kills: 1, deaths: 0, assists: 0 }, { index: 1, score: 0, kills: 0, deaths: 1, assists: 0 }] }),
      ev("PlayerKilled", "game-g1", { tick: 400, victim: 0, kind: "suicide" }),
    ]);
    const g = s.games.g1!;
    expect(g.kills).toHaveLength(2);
    expect(g.kills[1]!.killer).toBeNull();
    expect(standings(g)[0]!.name).toBe("Mochi");
    expect(liveGames(s)).toHaveLength(1);
    applyEvent(s, ev("GameEnded", "game-g1", { tick: 900, reason: "finished", winner: { player: 0 }, players: [{ index: 0, score: 10, kills: 10, deaths: 1, assists: 0 }] }, "2026-11-15T20:10:00.000Z"));
    expect(g.winner).toEqual({ player: 0 });
    expect(g.status).toBe("ended");
    expect(g.ended_at).toBe("2026-11-15T20:10:00.000Z");
    expect(g.scores[0]!.score).toBe(10);
    expect(g.last_tick).toBe(900);
    expect(liveGames(s)).toHaveLength(0);
    expect(endedGames(s)).toHaveLength(1);
    expect(g.positions.length).toBe(5);
  });

  test("join and leave", () => {
    const s = seeded();
    applyEvent(s, ev("PlayerJoined", "game-g1", { player: { index: 3, name: "Late", team: 3 } }));
    applyEvent(s, ev("PlayerLeft", "game-g1", { index: 2 }));
    const g = s.games.g1!;
    expect(g.players[3]!.name).toBe("Late");
    expect(g.scores[3]!.score).toBe(0);
    expect(g.players[2]!.left).toBe(true);
  });

  test("team standings", () => {
    const s = initialState();
    applyEvents(s, [
      ev("GameStarted", "game-t", { game_id: "t", map: "orchard", mode: "multiplayer", team_play: true, players: [
        { index: 0, name: "a", team: 0 }, { index: 1, name: "b", team: 1 }, { index: 2, name: "c", team: 0 },
      ] }),
      ev("ScoreChanged", "game-t", { tick: 1, players: [{ index: 1, score: 3, kills: 3, deaths: 0, assists: 0 }], teams: [{ team: 0, score: 1 }, { team: 1, score: 3 }] }),
    ]);
    const ts = teamStandings(s.games.t!);
    expect(ts.map((t) => t.team)).toEqual([1, 0]);
    expect(ts[1]!.players.map((p) => p.name).sort()).toEqual(["a", "c"]);
  });

  test("player stats from final scoreboards and the winner object", () => {
    const s = seeded();
    applyEvents(s, [
      ev("PlayerKilled", "game-g1", { tick: 1, victim: 1, killer: 0, kind: "kill", pos: [1, 2, 3] }),
      ev("GameEnded", "game-g1", { tick: 5, reason: "finished", winner: { player: 0 }, players: [
        { index: 0, score: 2, kills: 2, deaths: 2, assists: 0 }, { index: 1, score: 1, kills: 1, deaths: 1, assists: 1 },
      ] }),
    ]);
    expect(s.games.g1!.kills[0]!.pos).toEqual([1, 2, 3]);
    expect(playerStats(s, A)).toEqual({ games: 1, kills: 2, deaths: 2, wins: 1, live: 0 });
    expect(playerStats(s, B)).toEqual({ games: 1, kills: 1, deaths: 1, wins: 0, live: 0 });
  });

  test("team winner and draws", () => {
    const s = initialState();
    applyEvents(s, [
      ev("GameStarted", "game-t", { game_id: "t", map: "m", mode: "multiplayer", team_play: true, tick: 300, players: [
        { index: 0, name: "a", xuid: A, team: 1 }, { index: 1, name: "b", xuid: B, team: 0 },
      ] }),
      ev("GameEnded", "game-t", { tick: 900, reason: "finished", winner: { team: 1 } }),
      ev("GameStarted", "game-d", { game_id: "d", map: "m", mode: "multiplayer", team_play: false, players: [{ index: 0, name: "a", xuid: A, team: 0 }] }),
      ev("GameEnded", "game-d", { tick: 9, reason: "quit", winner: null }),
    ]);
    expect(s.games.t!.start_tick).toBe(300);
    expect(playerStats(s, A).wins).toBe(1);
    expect(playerStats(s, B).wins).toBe(0);
    expect(s.games.d!.winner).toBeNull();
  });

  test("snapshots join the stream: overlap is harmless", () => {
    const s = initialState();
    applyAccountsSnapshot(s, [{ xuid: A, gamertag: "Mochi", created_at: "2026-11-01T00:00:00Z", online: true }]);
    applyPresenceSnapshot(s, [{ xuid: A, gamertag: "Mochi", state: "playing", game_id: "g1", since: "2026-11-15T20:00:00Z" }]);
    applyGameSnapshot(s, {
      game_id: "g1", map: "teacup", mode: "multiplayer", variant: "Rumble", started_at: "2026-11-15T20:00:00Z",
      players: [{ index: 0, name: "Mochi", xuid: A, team: 0 }, { index: 1, name: "Guest", team: 1 }],
      team_play: false, score_limit: 10, position: 12,
      scoreboard: [{ index: 0, score: 3, kills: 3, deaths: 0, assists: 0 }],
      kills: [{ position: 11, at: "x", tick: 90, victim: 1, killer: 0, kind: "kill", pos: [0, 0, 0] }],
    });
    s.position = 10; // the oldest snapshot position
    // The stream repeats GameStarted and the kill at 11: neither resets nor duplicates.
    resetPos();
    for (let i = 0; i < 9; i++) ev("X", "x", {});
    applyEvents(s, [
      ev("GameStarted", "game-g1", { game_id: "g1", map: "teacup", mode: "multiplayer", team_play: false, players: [] }),
      ev("PlayerKilled", "game-g1", { tick: 90, victim: 1, killer: 0, kind: "kill" }),
      ev("ScoreChanged", "game-g1", { tick: 95, players: [{ index: 0, score: 3, kills: 3, deaths: 0, assists: 0 }] }),
      ev("PlayerKilled", "game-g1", { tick: 120, victim: 0, killer: 1, kind: "kill" }),
    ]);
    const g = s.games.g1!;
    expect(Object.keys(g.players)).toHaveLength(2);
    expect(g.scores[0]!.score).toBe(3);
    expect(g.kills.map((k) => k.position)).toEqual([11, 13]);
    expect(s.accounts[A]!.presence?.state).toBe("playing");
  });

  test("seedTail merges older events in order", () => {
    const s = seeded();
    seedTail(s, [{ position: -1, stream: "s", version: 1, type: "Old", at: "", data: {} }, { ...s.tail[0]! }]);
    expect(s.tail[0]!.type).toBe("Old");
    expect(new Set(s.tail.map((e) => e.position)).size).toBe(s.tail.length);
  });

  test("tail is capped and counts types", () => {
    const s = initialState();
    for (let i = 0; i < TAIL_LIMIT + 20; i++) applyEvent(s, ev("SignedIn", "presence-x", { xuid: A }));
    expect(s.tail).toHaveLength(TAIL_LIMIT);
    expect(s.typeCounts.SignedIn).toBe(TAIL_LIMIT + 20);
    expect(s.tail[s.tail.length - 1]!.position).toBe(s.position);
  });

  test("only the server's own grant changes who may invite, and one with no author does not stop the stream", () => {
    const s = seeded();
    const grant = ev("InviteGrantSet", `account-${A}`, { xuid: A, gamertag: "Mochi", open_cap: 3 });
    applyEvents(s, [grant]);
    expect(s.accounts[A]!.invite_grant).toBeNull();
    applyEvents(s, [{ ...ev("InviteGrantSet", grant.stream, grant.data), author: `acct:${A}@h` }]);
    expect(s.accounts[A]!.invite_grant).toBeNull();
    applyEvents(s, [{ ...ev("InviteGrantSet", grant.stream, grant.data), author: "server:h" }]);
    expect(s.accounts[A]!.invite_grant).toEqual({ open_cap: 3 });
  });
});

describe("medals", () => {
  const snap = (position: number | undefined, medals: Array<{ player: number; name: string; xuid?: string; medals: Record<string, number> }> | undefined) => ({
    game_id: "g1", map: "teacup", mode: "multiplayer", started_at: "2026-11-15T20:00:00Z",
    players: [{ index: 0, name: "Mochi", xuid: A, team: 0 }, { index: 1, name: "Guest", team: 1 }],
    ...(position === undefined ? {} : { position }), ...(medals ? { medals } : {}),
  });

  test("a game read's medals land on the game, by slot, a reused seat's rows summed", () => {
    const s = initialState();
    applyGameSnapshot(s, snap(5, [
      { player: 0, name: "Mochi", xuid: A, medals: { "double-kill": 2, "superbounce": 1 } },
      { player: 1, name: "Guest", medals: { "incel": 1 } },
      // The seat taken again after a leave: a new row, the same slot.
      { player: 1, name: "Later", medals: { "incel": 1, "new-medal": 1 } },
    ]));
    const g = s.games.g1!;
    expect(g.medals).toEqual({ 0: { "double-kill": 2, "superbounce": 1 }, 1: { "incel": 2, "new-medal": 1 } });
    expect(g.medals_at).toBe(5);
    // A game with none leaves `medals` out.
    applyGameSnapshot(s, { ...snap(6, undefined), game_id: "g2" });
    expect(s.games.g2!.medals).toEqual({});
  });

  test("a streamed GameMedal adds one award; a repeat at the same position doesn't", () => {
    const s = seeded();
    const award = ev("GameMedal", "game-g1", { tick: 40, player: 0, medal: "double-kill" });
    applyEvent(s, award);
    applyEvent(s, ev("GameMedal", "game-g1", { tick: 50, player: 2, medal: "killing-spree" }));
    expect(s.games.g1!.medals).toEqual({ 0: { "double-kill": 1 }, 2: { "killing-spree": 1 } });
    expect(s.games.g1!.medal_events.map((m) => m.position)).toEqual([award.position, award.position + 1]);
    expect(s.games.g1!.positions).toContain(award.position);
    expect(applyEvent(s, award)).toBe(false);
    expect(s.games.g1!.medals[0]).toEqual({ "double-kill": 1 });
    // Malformed awards count nothing.
    applyEvent(s, ev("GameMedal", "game-g1", { tick: 60, player: "x", medal: "rampage" }));
    applyEvent(s, ev("GameMedal", "game-g1", { tick: 60, player: 0 }));
    expect(Object.keys(s.games.g1!.medals[0]!)).toEqual(["double-kill"]);
  });

  test("a read that overlaps the stream doesn't count an award twice", () => {
    const s = initialState();
    applyGameSnapshot(s, snap(10, [{ player: 0, name: "Mochi", xuid: A, medals: { "double-kill": 1 } }]));
    s.position = 8; // the stream resumes before the read
    resetPos();
    for (let i = 0; i < 8; i++) ev("X", "x", {});
    applyEvents(s, [
      // Position 9 and 10: the read already counts them.
      ev("ScoreChanged", "game-g1", { tick: 10, players: [] }),
      ev("GameMedal", "game-g1", { tick: 20, player: 0, medal: "double-kill" }),
      // Position 11: new.
      ev("GameMedal", "game-g1", { tick: 30, player: 0, medal: "triple-kill" }),
    ]);
    expect(s.games.g1!.medals[0]).toEqual({ "double-kill": 1, "triple-kill": 1 });
  });

  test("a later read replaces the medals and adds back only awards past it", () => {
    const s = seeded();
    applyEvents(s, [
      ev("GameMedal", "game-g1", { tick: 40, player: 0, medal: "double-kill" }), // 6
      ev("GameMedal", "game-g1", { tick: 50, player: 0, medal: "double-kill" }), // 7
    ]);
    // Read at 6: it counts the first award, not the second.
    applyGameSnapshot(s, snap(6, [
      { player: 0, name: "Mochi", xuid: A, medals: { "double-kill": 1, "superbounce": 3 } },
    ]));
    expect(s.games.g1!.medals[0]).toEqual({ "double-kill": 2, "superbounce": 3 });
    expect(s.games.g1!.medal_events.map((m) => m.position)).toEqual([7]);
    // A read without a position counts up to what the state has seen (7).
    applyGameSnapshot(s, snap(undefined, [{ player: 0, name: "Mochi", xuid: A, medals: { "double-kill": 2, "superbounce": 3 } }]));
    expect(s.games.g1!.medals[0]).toEqual({ "double-kill": 2, "superbounce": 3 });
    expect(s.games.g1!.medal_events).toEqual([]);
    // An older read than the one taken is ignored.
    applyGameSnapshot(s, snap(3, []));
    expect(s.games.g1!.medals[0]).toEqual({ "double-kill": 2, "superbounce": 3 });
  });
});
