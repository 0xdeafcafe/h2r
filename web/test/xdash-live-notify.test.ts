// The Live notifications (owner's decision M3): sounds and live counts,
// no toast (dash/liveFlow.ts notifyCues, dash/dashSound.ts).
import { describe, expect, test } from "bun:test";
import { liveStatus, notifyCues, notifySnapshot, type LiveData } from "../src/dash/liveFlow";
import { DASH_SOUND } from "../src/dash/dashSound";
import type { FriendRow } from "../src/xdash/friendsModel";

const row = (kind: FriendRow["kind"], xuid: string): FriendRow => ({ kind, key: `${kind}:${xuid}`, word: xuid, mark: null, xuid, detail: [xuid] });
const snap = (rows: FriendRow[], invites: number[] = []) =>
  notifySnapshot({ rows, mail: invites.map((id) => ({ kind: "invite" as const, id, from: "x", gamertag: "X", sessionId: "s", sentAt: 0 })) });

describe("the notifications", () => {
  const base = snap([row("online", "c"), row("offline", "k")], [1]);

  test("quiet on the first read", () => {
    expect(notifyCues(null, base)).toEqual([]);
    expect(notifyCues(base, base)).toEqual([]);
  });

  test("one sound for each kind of change", () => {
    expect(notifyCues(base, snap([row("online", "c"), row("offline", "k")], [1, 2]))).toEqual(["invite"]);
    expect(notifyCues(base, snap([row("request", "a"), row("online", "c"), row("offline", "k")], [1]))).toEqual(["request"]);
    expect(notifyCues(base, snap([row("playing", "c"), row("away", "k")], [1]))).toEqual(["online"]);
    expect(notifyCues(base, snap([row("offline", "c"), row("offline", "k")], [1]))).toEqual(["offline"]);
    // An invitation answered or a request accepted is no sound.
    expect(notifyCues(base, snap([row("online", "c"), row("offline", "k")]))).toEqual([]);
  });

  test("the counts are the data's: pending invitations, friends online, requests to you", () => {
    const d: LiveData = { rows: [row("request", "a"), row("playing", "j"), row("away", "m"), row("offline", "k")], ctx: { sessions: [], viewer: "me" }, mail: [{ kind: "text", id: 3, from: "c", gamertag: "C", text: "hi", sentAt: 0 }, { kind: "invite", id: 4, from: "j", gamertag: "J", sessionId: "s", sentAt: 0 }], now: 0 };
    expect(liveStatus(d)).toEqual(["1 Game Invitation", "2 Friends Online", "1 Friend Request"]);
  });

  test("the four cues are by ear, quieter than a move's for presence", () => {
    expect(DASH_SOUND.invite.notes).toHaveLength(3);
    expect(DASH_SOUND.request.notes).toHaveLength(2);
    expect(DASH_SOUND.online.peak).toBeLessThan(DASH_SOUND.move.peak);
    expect(DASH_SOUND.offline.to).toBeLessThan(DASH_SOUND.offline.from);
  });
});
