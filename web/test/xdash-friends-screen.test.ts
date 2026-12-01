// The FRIENDS screen on the Live level (docs/live/web/xdash/friends.md):
// its states (dash/liveFlow.ts), INVITE TO GAME (F5), and the level's
// crossfade and message window (xdash/live.ts).
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import type { FriendsDoc } from "../src/api/social";
import type { MailboxItem } from "../src/api/mailbox";
import { parseSession, type Session } from "../src/lib/sessions";
import { canInvite, friendActions, friendsRows, hostedSession, type FriendCtx, type PresenceInfo } from "../src/xdash/friendsModel";
import { ASK, liveBack, liveFollow, liveFromPath, liveLit, livePath, livePick, livePickIndex, liveResolve, liveView, pointerMoved, type LiveData, type LiveState } from "../src/dash/liveFlow";
import { createLiveScreen, LIVE_STATE_FADE, MESSAGE_LINES, messageWindow } from "../src/xdash/live";

// The replica's words are painted on canvases: a stand-in, as only the scene matters here.
const ctx2d: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx2d), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx2d, style: {} }) };

const NOW = Date.parse("2026-12-01T12:00:00Z");
const ago = (h: number) => new Date(NOW - h * 3600_000).toISOString();
const doc: FriendsDoc = {
  friends: [
    { xuid: "c1", gamertag: "Cortana", friends_since: ago(999), presence: null },
    { xuid: "j1", gamertag: "Johnson", friends_since: ago(999), presence: null },
    { xuid: "k1", gamertag: "Kat", friends_since: ago(999), presence: null },
  ],
  requests_in: [{ xuid: "a1", gamertag: "Arbiter", at: ago(2) }],
  requests_out: [{ xuid: "m1", gamertag: "Miranda Keyes", at: ago(24) }],
};
const P: Record<string, PresenceInfo> = { c1: { kind: "online", game_id: null }, j1: { kind: "playing", game_id: "g1" } };
const presence = (x: string): PresenceInfo => P[x] ?? { kind: "offline", game_id: null };

function session(host: string, players: Record<string, string> = {}, visibility = "public"): Session {
  const s = parseSession({
    session_id: host === "me" ? "00000000000000aa" : "0123456789abcdef", host_xuid: host, host_gamertag: host, state: "open", players,
    advertisement: { flags: "custom", map: "maps\\lockout.map", name: "Slayer", visibility, slots: { public_filled: 2, public_open: 6, private_filled: 0, private_open: 0 } },
  });
  if (!s) throw new Error("bad session");
  return s;
}

const mail: MailboxItem[] = [
  { kind: "invite", id: 30, from: "j1", gamertag: "Johnson", sessionId: "0123456789abcdef", sentAt: NOW / 1000 - 300 },
  { kind: "text", id: 20, from: "c1", gamertag: "Cortana", text: "Meet me on Lockout.", sentAt: NOW / 1000 - 7200 },
];

function data(over: Partial<FriendCtx> = {}, items: MailboxItem[] = mail): LiveData {
  const sessions = over.sessions ?? [session("j1")];
  return { rows: friendsRows(doc, presence, NOW, sessions), ctx: { sessions, viewer: "me", viewerOnline: true, ...over }, mail: items, now: NOW };
}

describe("INVITE TO GAME (F5): the party's leader invites, as the game and server do", () => {
  const row = (d: LiveData, key: string) => d.rows.find((r) => r.key === key)!;

  test("shown while you host an open session the friend isn't in, second after JOIN GAME", () => {
    const d = data({ sessions: [session("me", { k1: "" }), session("j1")] });
    expect(hostedSession(d.ctx)?.host_xuid).toBe("me");
    expect(friendActions(row(d, "f:c1"), d.ctx).map((a) => a.id)).toEqual(["invite", "message", "game", "remove"]);
    // Kat is in your game already: no bar.
    expect(canInvite(row(d, "f:k1"), d.ctx)).toBe(false);
    // Requests never carry it.
    expect(friendActions(row(d, "in:a1"), d.ctx).map((a) => a.id)).toEqual(["accept", "decline", "game"]);
  });

  test("at every party privacy: invitations pass the session's visibility", () => {
    for (const v of ["public", "friends", "invite"]) {
      const d = data({ sessions: [session("me", {}, v)] });
      expect(canInvite(row(d, "f:c1"), d.ctx)).toBe(true);
    }
  });

  test("no bar while you host nothing, aren't signed in to the game, or only play in another's game", () => {
    expect(canInvite(row(data(), "f:c1"), data().ctx)).toBe(false);
    const offline = data({ sessions: [session("me")], viewerOnline: false });
    expect(canInvite(row(offline, "f:c1"), offline.ctx)).toBe(false);
    const member = data({ sessions: [session("j1", { me: "" })] });
    expect(canInvite(row(member, "f:c1"), member.ctx)).toBe(false);
  });
});

describe("the FRIENDS states (liveFlow.ts)", () => {
  const d = data();

  test("FRIENDS: the rows, their marks and details, the pocket and the status lines", () => {
    const v = liveView({ kind: "friends" }, d);
    expect(v.pocket).toBe("FRIENDS");
    expect(v.bars.map((b) => b.word)).toEqual(["Arbiter", "Johnson", "Cortana", "Kat", "Miranda Keyes", "ADD FRIEND"]);
    expect(v.bars.map((b) => b.mark)).toEqual(["request", "online", "online", null, null, null]);
    expect(v.status).toEqual(["1 Game Invitation", "2 Friends Online", "1 Friend Request"]);
    expect(v.detail[2]).toBe("Cortana\nOnline");
    expect(v.scroll).toBe(false);
  });

  test("A on a friend opens its state; its bars; the status lines hide", () => {
    const p = livePick({ kind: "friends" }, 1, d);
    expect(p).toEqual({ kind: "state", to: { kind: "friend", key: "f:j1" } });
    const v = liveView({ kind: "friend", key: "f:j1" }, d);
    expect(v.bars.map((b) => b.word)).toEqual(["JOIN GAME", "SEND MESSAGE", "HALO 2", "REMOVE FRIEND"]);
    expect(v.status).toBeNull();
    expect(v.pocket).toBe("FRIENDS");
    const since = new Date(d.rows.find((r) => r.key === "f:j1")!.friendsSince!);
    expect(v.detail[0]!.split("\n").at(-1)).toBe(`Friends since ${since.getMonth() + 1}/${since.getDate()}/${since.getFullYear()}`);
    // The list's own detail keeps to presence; the line is the friend state's.
    expect(liveView({ kind: "friends" }, d).detail[1]!).not.toContain("Friends since");
    expect(livePick({ kind: "friends" }, 5, d)).toEqual({ kind: "add" });
  });

  test("HALO 2 (F4 (a)): its own list on the same level, and B back to the friend on HALO 2", () => {
    expect(livePick({ kind: "friend", key: "f:j1" }, 2, d)).toEqual({ kind: "state", to: { kind: "game", key: "f:j1" } });
    const g = liveView({ kind: "game", key: "f:j1" }, d);
    expect(g.bars.map((b) => b.word)).toEqual(["WATCH GAME", "SERVICE RECORD"]);
    expect(g.detail[0]!.split("\n").slice(0, 2)).toEqual(["Johnson", "Halo 2"]);
    expect(g.id).not.toBe(liveView({ kind: "friend", key: "f:j1" }, d).id);
    const back = liveBack({ kind: "game", key: "f:j1" }, d);
    expect(back).toEqual({ kind: "friend", key: "f:j1", lit: "game" });
    expect(liveView(back as never, d).lit).toBe(2);
    // A friend not playing: SERVICE RECORD alone.
    expect(liveView({ kind: "game", key: "f:c1" }, d).bars.map((b) => b.word)).toEqual(["SERVICE RECORD"]);
  });

  test("B from a friend lands on its row; from the list it flies to the main menu", () => {
    const to = liveBack({ kind: "friend", key: "f:c1" }, d);
    expect(to).toEqual({ kind: "friends", lit: "f:c1" });
    expect(liveView(to as never, d).lit).toBe(2);
    expect(liveBack({ kind: "friends" }, d)).toBe("menu");
  });

  test("a friend gone from the data falls back to the list", () => {
    expect(liveResolve({ kind: "friend", key: "f:gone" }, d)).toEqual({ kind: "friends" });
  });

  test("the questions ask with the gamertag", () => {
    expect(ASK.remove("Johnson")).toBe("Remove Johnson from your friends?");
    expect(ASK.decline("Arbiter")).toBe("Decline Arbiter's friend request?");
    expect(ASK.cancel("Kat")).toBe("Cancel your friend request to Kat?");
  });

  test("routes: a friend by gamertag (any case), the HALO 2 state on its friend's", () => {
    expect(livePath({ kind: "friend", key: "f:m1" }, d)).toBe("/dash/friends");
    expect(livePath({ kind: "friend", key: "out:m1" }, d)).toBe("/dash/friends/Miranda%20Keyes");
    expect(livePath({ kind: "game", key: "f:c1" }, d)).toBe("/dash/friends/Cortana");
    expect(liveFromPath("friends", "cortana", d)).toEqual({ kind: "friend", key: "f:c1" });
    expect(liveFromPath("friends", "Nobody", d)).toEqual({ kind: "friends" });
    expect(liveFromPath("friends", "ADD FRIEND", d)).toEqual({ kind: "friends" });
  });

  test("the status lines show on every list state, zeros written (ACCOUNT, FRIENDS, MESSAGES)", () => {
    const none: LiveData = { rows: friendsRows({ friends: [], requests_in: [], requests_out: [] }, presence, NOW), ctx: { sessions: [], viewer: "me" }, mail: [], now: NOW };
    const zeros = ["0 Game Invitations", "0 Friends Online", "0 Friend Requests"];
    for (const kind of ["account", "friends", "messages"] as const) expect(liveView({ kind }, none).status).toEqual(zeros as [string, string, string]);
    // Drawn: each line's holder is shown and holds its words.
    const s = createLiveScreen();
    s.showStatus(true);
    s.setStatus(zeros as [string, string, string]);
    ["Text_FRIENDS_01", "Text_FRIENDS_02", "Text_FRIENDS_03"].forEach((n, i) => {
      const h = s.level.group.getObjectByName(n)!;
      expect(h.visible).toBe(true);
      const said: string[] = [];
      h.traverse((x) => { if ("lines" in x) said.push(...(x.lines as { text: string }[]).map((l) => l.text)); });
      expect(said.join(" ")).toBe(zeros[i]!);
    });
  });

  describe("the highlight follows people, not places (liveLit, livePickIndex, pointerMoved)", () => {
    const view = (rows: string[], lit = 0) => ({ id: "friends", bars: rows.map((key) => ({ key, word: key, mark: null })), lit });
    const drawn = (v: ReturnType<typeof view>, selected: number, moved: boolean) => ({ id: v.id, keys: v.bars.map((b) => b.key), selected, moved });

    test("opening FRIENDS lights the first row, not ADD FRIEND, as the rows land", () => {
      // The empty document first (ADD FRIEND alone), then the rows with a request on top.
      const empty = view(["add"]);
      const full = liveView({ kind: "friends" }, d);
      expect(full.bars[0]!.key).toBe("in:a1");
      expect(liveLit(drawn(empty, 0, false), full)).toBe(0);
    });

    test("B from a friend lights that friend, wherever presence put the row", () => {
      const back = liveBack({ kind: "friend", key: "f:c1" }, d);
      const v = liveView(back as LiveState, d);
      expect(v.bars[v.lit]!.key).toBe("f:c1");
      // Untouched, a re-sort keeps the entry row by key (liveView finds it again).
      const moved = { ...v, bars: [...v.bars].reverse(), lit: [...v.bars].reverse().findIndex((b) => b.key === "f:c1") };
      expect(moved.bars[liveLit(drawn(v as never, v.lit, false), moved)]!.key).toBe("f:c1");
    });

    test("a moved highlight stays on its person as the rows re-sort", () => {
      const before = view(["in:a1", "f:j1", "f:c1", "add"]);
      // Mochi (f:c1) lit by hand; Johnson goes offline and drops below.
      const after = view(["in:a1", "f:c1", "f:j1", "add"]);
      expect(liveLit(drawn(before, 2, true), after)).toBe(1);
      // A new state lands on its own lit.
      expect(liveLit(drawn(before, 2, true), { ...after, id: "friend:f:c1", lit: 0 })).toBe(0);
      // A by pick: the lit key's place now, else the index.
      expect(livePickIndex(after, "f:c1", 2)).toBe(1);
      expect(livePickIndex(after, "gone", 2)).toBe(2);
      expect(livePickIndex(null, "f:c1", 2)).toBe(2);
    });

    test("a bar drawn anew under a resting pointer isn't pointed at", () => {
      expect(pointerMoved({ x: 10, y: 20 }, 10, 20)).toBe(false);
      expect(pointerMoved({ x: 10, y: 20 }, 11, 20)).toBe(true);
      expect(pointerMoved(null, 10, 20)).toBe(true);
    });
  });

  // The route's effect (Dashboard.tsx) applies `liveFollow` until it gives
  // null. Picking FRIENDS on the main menu ran it with the page's address
  // still "/" (the router writes it once the navigation settles): a route
  // that never reads back as itself, and the effect set a fresh state on
  // every run until the stack ran out.
  test("following a route settles, whatever the address says", () => {
    const settle = (section: "account" | "friends" | "messages", tag: string | undefined, path: string) => {
      let state: LiveState = { kind: "friends" }, runs = 0;
      for (let next = liveFollow(state, { section, tag, path }, d); next; next = liveFollow(state, { section, tag, path }, d)) {
        state = next;
        if (++runs > 2) throw new Error(`no fixed point for ${path}`);
      }
      return state;
    };
    expect(settle("friends", undefined, "/")).toEqual({ kind: "friends" });
    expect(settle("account", undefined, "/")).toEqual({ kind: "account" });
    expect(settle("account", "signins", "/dash/account/signins/")).toEqual({ kind: "signins" });
    expect(settle("friends", "cortana", "/dash/friends/cortana")).toEqual({ kind: "friend", key: "f:c1" });
    expect(settle("friends", "Nobody", "/dash/friends/Nobody")).toEqual({ kind: "friends" });
    expect(settle("messages", "999", "/dash/messages/999")).toEqual({ kind: "messages" });
    expect(settle("messages", "20", "/dash/messages/20")).toEqual({ kind: "message", id: 20 });
    // A state that says its route is kept, `lit` and all.
    expect(liveFollow({ kind: "friends", lit: "f:c1" }, { section: "friends", tag: undefined, path: "/dash/friends" }, d)).toBeNull();
  });
});

describe("the Live level's state crossfade and message window (live.ts)", () => {
  const fades = (o: THREE.Object3D) => {
    const out: number[] = [];
    o.traverse((x) => { const u = ((x as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms?.fade; if ((x as THREE.Mesh).isMesh && u) out.push(u.value as number); });
    return out;
  };

  test("a state change crossfades the words over 0.25 s [by-eye, the List's STATE_FADE]", () => {
    expect(LIVE_STATE_FADE).toBe(0.25);
    const s = createLiveScreen();
    s.setRows([{ word: "ALPHA" }, { word: "BETA" }]);
    s.advance(0);
    s.crossfade(10, () => s.setRows([{ word: "GAMMA" }]));
    expect(s.fading).toBe(true);
    const named = (n: string) => s.level.group.getObjectByName(n)!;
    const word = named("text_menu_01");
    // Two word nodes under the first bar's holder while it crossfades: old and new.
    s.advance(10 + LIVE_STATE_FADE / 2);
    const mid = fades(word);
    expect(mid.some((v) => v > 0.4 && v < 0.6)).toBe(true);
    s.advance(10 + LIVE_STATE_FADE);
    expect(s.fading).toBe(false);
    expect(fades(word).every((v) => v === 1)).toBe(true);
  });

  // Each word paints its own texture and material: a replaced one undisposed
  // held GPU memory until the context was lost and the level's text with it.
  test("a replaced word gives up its material, at once or when its crossfade ends", () => {
    const s = createLiveScreen();
    s.setStatus(["0 Game Invitations", "0 Friends Online", "0 Friend Requests"]);
    const holder = s.level.group.getObjectByName("Text_FRIENDS_01")!;
    const disposed = (o: THREE.Object3D) => {
      const seen: boolean[] = [];
      o.traverse((x) => { const m = (x as THREE.Mesh).material as THREE.Material | undefined; if ((x as THREE.Mesh).isMesh && m) { const i = seen.push(false) - 1; m.addEventListener("dispose", () => { seen[i] = true; }); } });
      return () => seen.length > 0 && seen.every(Boolean);
    };
    // The filled word: bodyText's group (it carries its `lines`).
    const word = () => { let w: THREE.Object3D | null = null; holder.traverse((x) => { if ("lines" in x) w = x; }); return w! as THREE.Object3D; };
    const first = word();
    const gone = disposed(first);
    s.setStatus(["1 Game Invitation", "0 Friends Online", "0 Friend Requests"]);
    expect(first.parent).toBeNull();
    expect(gone()).toBe(true);
    const second = word();
    const gone2 = disposed(second);
    s.crossfade(5, () => s.setStatus(["2 Game Invitations", "0 Friends Online", "0 Friend Requests"]));
    expect(gone2()).toBe(false);
    s.advance(5 + LIVE_STATE_FADE);
    expect(gone2()).toBe(true);
  });

  test("a change without a crossfade swaps at once", () => {
    const s = createLiveScreen();
    s.setRows([{ word: "ALPHA" }]);
    expect(s.fading).toBe(false);
  });

  test("the message area holds 8 lines [derived]; a list cuts with …, a message scrolls", () => {
    expect(MESSAGE_LINES).toBe(8);
    const measure = (t: string) => t.length * 0.6;
    const long = Array.from({ length: 40 }, (_, i) => `word${i}`).join(" ");
    const cut = messageWindow(long, { cut: true }, measure);
    expect(cut.text.split("\n")).toHaveLength(8);
    expect(cut.text.endsWith("…")).toBe(true);
    expect(cut.lines).toBeGreaterThan(8);
    const scrolled = messageWindow(long, { top: 99 }, measure);
    expect(scrolled.top).toBe(cut.lines - 8);
    expect(scrolled.text.endsWith("…")).toBe(false);
    expect(messageWindow("short", { cut: true }, measure)).toEqual({ text: "short", lines: 1, top: 0 });
  });

  test("the page's targets: shown bars, arrows past four rows, and the pods", () => {
    const s = createLiveScreen();
    s.setRows(["A", "B", "C", "D", "E"].map((word) => ({ word })));
    const keys = s.targets().map((t) => t.key);
    expect(keys).toEqual(["bar:0", "bar:1", "bar:2", "bar:3", "down", "B", "A"]);
    expect(s.point(2)).toBe(true);
    expect(s.selected).toBe(2);
    expect(s.scroll(1)).toBe(true);
  });
});
