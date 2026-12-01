// The ACCOUNT screen on the Live level (docs/live/web/xdash/account.md,
// "ACCOUNT and SIGNED IN"): its four bars, the message of the day, the live
// counts, SIGNED IN's devices and their sign-outs (dash/liveFlow.ts).
import { describe, expect, test } from "bun:test";
import type { MailboxItem } from "../src/api/mailbox";
import type { SignIn } from "../src/state/signins";
import { OTHERS_KEY } from "../src/state/signins";
import { ACCOUNT_BARS, DEFAULT_MOTD, liveBack, liveFromPath, livePath, livePick, liveView, SIGN_OUT_OTHERS, SIGNINS_ERROR, SIGNINS_WAIT, type LiveData } from "../src/dash/liveFlow";
import { friendsRows } from "../src/xdash/friendsModel";

const NOW = Date.parse("2026-12-01T20:00:00Z");
const ago = (m: number) => new Date(NOW - m * 60_000).toISOString();
const here: SignIn = { kid: "k-here", kind: "browser", name: "Chrome on macOS", via: "signup", created_at: ago(1e4), last_seen: ago(0), current: true };
const chrome: SignIn = { kid: "k-win", kind: "browser", name: "Chrome on Windows", via: "code", created_at: ago(5e3), last_seen: ago(180), current: false };
const game: SignIn = { kid: "k-h2", kind: "game", name: "", via: "key", created_at: ago(2e3), last_seen: null, current: false };
const mail: MailboxItem[] = [{ kind: "invite", id: 7, from: "j1", gamertag: "Johnson", sessionId: "s", sentAt: NOW / 1000 - 60 }];
const doc = {
  friends: [{ xuid: "c1", gamertag: "Cortana", friends_since: ago(1e5), presence: null }],
  requests_in: [{ xuid: "a1", gamertag: "Arbiter", at: ago(10) }],
  requests_out: [],
};
const data = (o: Partial<LiveData> = {}): LiveData => ({
  rows: friendsRows(doc, (x) => (x === "c1" ? { kind: "online", game_id: null } : { kind: "offline", game_id: null }), NOW, []),
  ctx: { sessions: [], viewer: "me" },
  mail,
  now: NOW,
  ...o,
});

describe("ACCOUNT (liveFlow.ts)", () => {
  test("four bars, the pocket LIVE, the message of the day on every bar, the live counts", () => {
    const v = liveView({ kind: "account" }, data({ motd: "Halo 2 nights every Friday." }));
    expect(v.pocket).toBe("LIVE");
    expect(v.bars.map((b) => b.word)).toEqual(["SIGN-IN CODE", "SIGNED IN", "SWITCH ACCOUNT", "SIGN OUT"]);
    expect(v.bars.every((b) => b.mark === null)).toBe(true);
    expect(v.detail).toEqual(ACCOUNT_BARS.map(() => "Halo 2 nights every Friday."));
    expect(v.status).toEqual(["1 Game Invitation", "1 Friend Online", "1 Friend Request"]);
    expect(v.lit).toBe(0);
  });

  test("no message of the day: the default words", () => {
    expect(liveView({ kind: "account" }, data()).detail[0]).toBe(DEFAULT_MOTD);
    expect(liveView({ kind: "account" }, data({ motd: "  " })).detail[0]).toBe(DEFAULT_MOTD);
  });

  test("A: SIGN-IN CODE, SWITCH ACCOUNT and SIGN OUT are actions; SIGNED IN a state", () => {
    const d = data();
    expect(livePick({ kind: "account" }, 0, d)).toEqual({ kind: "account", id: "code" });
    expect(livePick({ kind: "account" }, 1, d)).toEqual({ kind: "state", to: { kind: "signins" } });
    expect(livePick({ kind: "account" }, 2, d)).toEqual({ kind: "account", id: "switch" });
    expect(livePick({ kind: "account" }, 3, d)).toEqual({ kind: "account", id: "signout" });
    expect(livePick({ kind: "account" }, 4, d)).toEqual({ kind: "none" });
  });

  test("B: ACCOUNT flies home; SIGNED IN back to ACCOUNT on its bar", () => {
    expect(liveBack({ kind: "account" }, data())).toBe("menu");
    const back = liveBack({ kind: "signins" }, data());
    expect(back).toEqual({ kind: "account", lit: "signins" });
    expect(liveView(back as never, data()).lit).toBe(1);
  });

  test("routes: /dash/account and /dash/account/signins", () => {
    const d = data();
    expect(livePath({ kind: "account" }, d)).toBe("/dash/account");
    expect(livePath({ kind: "signins" }, d)).toBe("/dash/account/signins");
    expect(liveFromPath("account", undefined, d)).toEqual({ kind: "account" });
    expect(liveFromPath("account", "signins", d)).toEqual({ kind: "signins" });
    expect(liveFromPath("account", "nope", d)).toEqual({ kind: "account" });
  });
});

describe("SIGNED IN (liveFlow.ts)", () => {
  test("the devices, then SIGN OUT ALL OTHERS; no status lines", () => {
    const v = liveView({ kind: "signins" }, data({ signins: [here, chrome, game] }));
    expect(v.pocket).toBe("LIVE");
    expect(v.bars.map((b) => b.word)).toEqual(["THIS BROWSER", "Chrome on Windows", "HALO 2", SIGN_OUT_OTHERS]);
    expect(v.status).toBeNull();
    expect(v.detail[1]).toBe("Chrome on Windows\nUsed 3 h ago\nSigned in with a code");
    expect(v.detail[0]).toBe("This browser\nSigned in here\nMade the account");
    expect(v.detail[3]).toBe("Signs out every browser and copy of Halo 2 but this one.\nAll 2 others");
  });

  test("only this browser: no SIGN OUT ALL OTHERS", () => {
    expect(liveView({ kind: "signins" }, data({ signins: [here] })).bars.map((b) => b.word)).toEqual(["THIS BROWSER"]);
  });

  test("while read, and unreadable: one bar, A does nothing", () => {
    expect(liveView({ kind: "signins" }, data({ signins: null })).bars.map((b) => b.word)).toEqual([SIGNINS_WAIT.word]);
    expect(liveView({ kind: "signins" }, data({ signins: "error" })).detail).toEqual([SIGNINS_ERROR.detail]);
    expect(livePick({ kind: "signins" }, 0, data({ signins: null }))).toEqual({ kind: "none" });
  });

  test("A asks before signing a device out; this browser's own signs out here", () => {
    const d = data({ signins: [here, chrome, game] });
    expect(livePick({ kind: "signins" }, 1, d)).toEqual({ kind: "signout", key: "k-win", here: false, ask: "Sign out Chrome on Windows? It will need your gamertag and sign-in code to sign in again." });
    expect(livePick({ kind: "signins" }, 0, d)).toMatchObject({ kind: "signout", key: "k-here", here: true });
    expect(livePick({ kind: "signins" }, 3, d)).toMatchObject({ kind: "signout", key: OTHERS_KEY, here: false });
  });

  test("a lit device keeps its bar across a refresh", () => {
    const v = liveView({ kind: "signins", lit: "k-h2" }, data({ signins: [here, chrome, game] }));
    expect(v.lit).toBe(2);
  });
});
