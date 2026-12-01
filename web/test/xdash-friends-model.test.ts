import { describe, expect, test } from "bun:test";
import type { FriendsDoc } from "../src/api/social";
import { parseSession, type Session } from "../src/lib/sessions";
import {
  friendActions, friendCounts, friendPanel, friendsRows, gameActions,
  type FriendCtx, type PresenceInfo,
} from "../src/xdash/friendsModel";

const NOW = Date.parse("2026-12-01T12:00:00Z");
const hoursAgo = (h: number) => new Date(NOW - h * 3600_000).toISOString();
const friend = (xuid: string, gamertag: string) => ({ xuid, gamertag, friends_since: hoursAgo(999), presence: null });

const doc: FriendsDoc = {
  friends: [
    friend("a1", "zeta"), friend("a2", "Beta"), friend("a3", "alpha"), friend("a4", "Gamma"),
    friend("a5", "delta"), friend("a6", "Eps"), friend("a7", "Quiet"),
  ],
  requests_in: [
    { xuid: "r1", gamertag: "Old", at: hoursAgo(48) },
    { xuid: "r2", gamertag: "New", at: hoursAgo(2) },
  ],
  requests_out: [{ xuid: "o2", gamertag: "waiter", at: hoursAgo(24) }, { xuid: "o1", gamertag: "Anna", at: hoursAgo(5) }],
};

const P: Record<string, PresenceInfo> = {
  a1: { kind: "online", game_id: null, since: hoursAgo(3) },
  a2: { kind: "online", game_id: null },
  a3: { kind: "playing", game_id: "g-1" },
  a4: { kind: "away", game_id: null, since: hoursAgo(1) },
  a5: { kind: "playing", game_id: null },
  a6: { kind: "offline", game_id: null, last_seen: hoursAgo(96) },
  a7: { kind: "offline", game_id: null },
};
const presence = (x: string): PresenceInfo => P[x] ?? { kind: "offline", game_id: null };

function session(over: Record<string, unknown> = {}, players: Record<string, string> = {}): Session {
  const s = parseSession({
    session_id: "0123456789abcdef", host_xuid: "a3", host_gamertag: "alpha", state: "open",
    since: new Date(NOW - 12 * 60_000).toISOString(), players,
    advertisement: {
      flags: "custom", map: "maps\\lockout.map", name: "Slayer", visibility: "public",
      slots: { public_filled: 6, public_open: 2, private_filled: 0, private_open: 0 }, ...over,
    },
  });
  if (!s) throw new Error("bad session");
  return s;
}

const rows = friendsRows(doc, presence, NOW, [session()]);
const byKey = (k: string) => rows.find((r) => r.key === k)!;

describe("friendsRows order", () => {
  test("requests newest first, playing, online, away, offline, outgoing, ADD FRIEND last", () => {
    expect(rows.map((r) => `${r.kind}:${r.word}`)).toEqual([
      "request:New", "request:Old",
      "playing:alpha", "playing:delta",
      "online:Beta", "online:zeta",
      "away:Gamma",
      "offline:Eps", "offline:Quiet",
      "outgoing:Anna", "outgoing:waiter",
      "add:ADD FRIEND",
    ]);
  });

  test("an empty list is only ADD FRIEND", () => {
    const r = friendsRows({ friends: [], requests_in: [], requests_out: [] }, presence, NOW);
    expect(r).toHaveLength(1);
    expect(r[0]).toMatchObject({ kind: "add", word: "ADD FRIEND", mark: null });
  });

  test("sorting ignores case and the word keeps the server's spelling", () => {
    const r = friendsRows({ friends: [friend("x1", "bob"), friend("x2", "Alice"), friend("x3", "CAROL")], requests_in: [], requests_out: [] }, () => ({ kind: "online", game_id: null }), NOW);
    expect(r.slice(0, 3).map((x) => x.word)).toEqual(["Alice", "bob", "CAROL"]);
  });

  test("marks", () => {
    expect(rows.map((r) => r.mark)).toEqual([
      "request", "request", "online", "online", "online", "online", "online", null, null, null, null, null,
    ]);
  });

  test("a playing row carries its game", () => {
    expect(byKey("f:a3").gameId).toBe("g-1");
    expect(byKey("f:a5").gameId).toBeUndefined();
  });
});

describe("detail lines", () => {
  test("playing, with its session", () => {
    expect(byKey("f:a3").detail).toEqual(["alpha", "Playing Halo 2", "lockout, Slayer", "12 min in, 6 of 8 players"]);
  });
  test("playing, no session known", () => {
    expect(byKey("f:a5").detail).toEqual(["delta", "Playing Halo 2"]);
  });
  test("online and away, with and without since", () => {
    expect(byKey("f:a1").detail).toEqual(["zeta", "Online", "Since 3h ago"]);
    expect(byKey("f:a2").detail).toEqual(["Beta", "Online"]);
    expect(byKey("f:a4").detail).toEqual(["Gamma", "Away", "Since 1h ago"]);
  });
  test("offline, with and without last seen", () => {
    expect(byKey("f:a6").detail).toEqual(["Eps", "Offline", "Last seen 4d ago"]);
    expect(byKey("f:a7").detail).toEqual(["Quiet", "Offline"]);
  });
  test("requests", () => {
    expect(byKey("in:r2").detail).toEqual(["New", "Wants to be your friend", "Sent 2h ago"]);
    expect(byKey("out:o2").detail).toEqual(["waiter", "Request sent 1d ago", "No answer yet"]);
  });
  test("ADD FRIEND", () => {
    expect(byKey("add").detail).toEqual(["Send a friend request to a gamertag."]);
  });
});

describe("actions", () => {
  const ctx = (sessions: Session[]): FriendCtx => ({ sessions, viewer: "me" });
  const words = (kind: string, c: FriendCtx) => friendActions(rows.find((r) => r.kind === kind)!, c).map((a) => a.word);

  test("playing: JOIN GAME only when the session is joinable", () => {
    expect(words("playing", ctx([session()]))).toEqual(["JOIN GAME", "SEND MESSAGE", "HALO 2", "REMOVE FRIEND"]);
    expect(words("playing", ctx([]))).toEqual(["SEND MESSAGE", "HALO 2", "REMOVE FRIEND"]);
    const full = session({ slots: { public_filled: 8, public_open: 0, private_filled: 0, private_open: 0 } });
    expect(words("playing", ctx([full]))).not.toContain("JOIN GAME");
    const mine = session({}, { me: "" });
    expect(words("playing", ctx([mine]))).not.toContain("JOIN GAME");
  });
  test("online, away, offline", () => {
    for (const k of ["online", "away", "offline"]) expect(words(k, ctx([]))).toEqual(["SEND MESSAGE", "HALO 2", "REMOVE FRIEND"]);
  });
  test("request to you, your request", () => {
    expect(words("request", ctx([]))).toEqual(["ACCEPT", "DECLINE", "HALO 2"]);
    expect(words("outgoing", ctx([]))).toEqual(["CANCEL REQUEST", "HALO 2"]);
  });
  test("add has none; HALO 2 is on every other row", () => {
    expect(words("add", ctx([]))).toEqual([]);
    for (const r of rows.filter((x) => x.kind !== "add")) {
      expect(friendActions(r, ctx([])).map((a) => a.id)).toContain("game");
    }
  });
  test("HALO 2's bars: WATCH GAME only for a friend in a game", () => {
    const c = ctx([]);
    expect(gameActions(byKey("f:a3"), c).map((a) => a.word)).toEqual(["WATCH GAME", "SERVICE RECORD"]);
    expect(gameActions(byKey("f:a5"), c).map((a) => a.word)).toEqual(["SERVICE RECORD"]);
    expect(gameActions(byKey("f:a1"), c).map((a) => a.word)).toEqual(["SERVICE RECORD"]);
    expect(gameActions(byKey("in:r1"), c).map((a) => a.id)).toEqual(["record"]);
  });
});

describe("the friend panel", () => {
  test("counts: online is playing, online and away", () => {
    expect(friendCounts(rows, 0)).toEqual({ invites: 0, friendsOnline: 5, requests: 2 });
  });
  test("plurals for 0, 1 and 2", () => {
    expect(friendPanel({ invites: 0, friendsOnline: 0, requests: 0 })).toEqual(["0 Game Invitations", "0 Friends Online", "0 Friend Requests"]);
    expect(friendPanel({ invites: 1, friendsOnline: 1, requests: 1 })).toEqual(["1 Game Invitation", "1 Friend Online", "1 Friend Request"]);
    expect(friendPanel({ invites: 2, friendsOnline: 2, requests: 2 })).toEqual(["2 Game Invitations", "2 Friends Online", "2 Friend Requests"]);
  });
});
