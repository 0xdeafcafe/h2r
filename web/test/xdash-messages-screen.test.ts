// The MESSAGES screen on the Live level (docs/live/web/xdash/friends.md,
// "MESSAGES"): the inbox, a message, an invitation, NONE YET (dash/liveFlow.ts).
import { describe, expect, test } from "bun:test";
import type { MailboxItem } from "../src/api/mailbox";
import { parseSession, type Session } from "../src/lib/sessions";
import { ASK, liveBack, liveFromPath, livePath, livePick, liveResolve, liveView, mailDetail, messageDrafts, NO_MESSAGES, NONE_YET, sentAgo, type LiveData } from "../src/dash/liveFlow";

const NOW = Date.parse("2026-12-01T20:00:00Z");
const S = NOW / 1000;
const lobby: Session = parseSession({
  session_id: "0123456789abcdef", host_xuid: "j1", host_gamertag: "Johnson", state: "open", players: { j1: "", x: "" },
  advertisement: { flags: "custom", map: "maps\\lockout.map", name: "Team Slayer", slots: { public_filled: 6, public_open: 2, private_filled: 0, private_open: 0 } },
})!;
const mail: MailboxItem[] = [
  { kind: "invite", id: 50, from: "j1", gamertag: "Johnson", sessionId: "0123456789abcdef", sentAt: S - 300 },
  { kind: "text", id: 40, from: "c1", gamertag: "Cortana", text: "Meet me on Lockout at 8.", sentAt: S - 7200 },
  { kind: "text", id: 30, from: "c1", gamertag: "Cortana", text: "Again?", sentAt: S - 3 * 86400 },
];
const data = (items: MailboxItem[] = mail, sessions: Session[] = [lobby]): LiveData => ({ rows: [], ctx: { sessions, viewer: "me" }, mail: items, now: NOW });

describe("MESSAGES (liveFlow.ts)", () => {
  test("the inbox: newest first by sender, invitations marked Icon_01, the pocket MESSAGES", () => {
    const v = liveView({ kind: "messages" }, data());
    expect(v.pocket).toBe("MESSAGES");
    expect(v.bars.map((b) => [b.word, b.mark])).toEqual([["Johnson", "invite"], ["Cortana", null], ["Cortana", null]]);
    expect(v.status?.[0]).toBe("1 Game Invitation");
    // The list cuts a long text (live.ts messageWindow, cut); the message's own state scrolls.
    expect(v.scroll).toBe(false);
  });

  test("the message area: sender and age, then the text; an invitation's game", () => {
    expect(mailDetail(mail[1]!, data())).toBe("Cortana, 2 h ago\nMeet me on Lockout at 8.");
    expect(mailDetail(mail[0]!, data()).split("\n")).toEqual(["Johnson, 5 min ago", "Invites you to a game of Halo 2", "lockout, Team Slayer", "6 of 8 players"]);
    // A closed session: the game's lines are left out, not invented.
    expect(mailDetail(mail[0]!, data(mail, []))).toBe("Johnson, 5 min ago\nInvites you to a game of Halo 2");
    expect(sentAgo(S - 30, NOW)).toBe("just now");
    expect(sentAgo(S - 3 * 86400, NOW)).toBe("3 d ago");
  });

  test("empty: one bar NONE YET and its words; A does nothing", () => {
    const v = liveView({ kind: "messages" }, data([]));
    expect(v.bars.map((b) => b.word)).toEqual([NONE_YET]);
    expect(v.detail).toEqual([NO_MESSAGES]);
    expect(livePick({ kind: "messages" }, 0, data([]))).toEqual({ kind: "none" });
  });

  test("a message: REPLY, DELETE, SERVICE RECORD; the text scrolls; B back on its row", () => {
    expect(livePick({ kind: "messages" }, 1, data())).toEqual({ kind: "state", to: { kind: "message", id: 40 } });
    const v = liveView({ kind: "message", id: 40 }, data());
    expect(v.bars.map((b) => b.word)).toEqual(["REPLY", "DELETE", "SERVICE RECORD"]);
    expect(v.scroll).toBe(true);
    expect(v.status).toBeNull();
    expect(livePick({ kind: "message", id: 40 }, 1, data())).toMatchObject({ kind: "mail", id: "delete" });
    const back = liveBack({ kind: "message", id: 40 }, data());
    expect(back).toEqual({ kind: "messages", lit: 40 });
    expect(liveView(back as never, data()).lit).toBe(1);
  });

  test("an invitation: JOIN GAME, DECLINE, BLOCK", () => {
    expect(liveView({ kind: "message", id: 50 }, data()).bars.map((b) => b.word)).toEqual(["JOIN GAME", "DECLINE", "BLOCK"]);
    expect(livePick({ kind: "message", id: 50 }, 2, data())).toMatchObject({ kind: "mail", id: "block" });
    expect(ASK.delete("Cortana")).toBe("Delete this message from Cortana?");
  });

  test("a deleted message falls back to the inbox; routes by id", () => {
    expect(liveResolve({ kind: "message", id: 99 }, data())).toEqual({ kind: "messages" });
    expect(livePath({ kind: "message", id: 40 }, data())).toBe("/dash/messages/40");
    expect(liveFromPath("messages", "40", data())).toEqual({ kind: "message", id: 40 });
    expect(liveFromPath("messages", "99", data())).toEqual({ kind: "messages" });
    expect(liveBack({ kind: "messages" }, data())).toBe("menu");
  });
});

describe("the message keyboard's drafts (messageDrafts)", () => {
  // A refused send to Biscuit opened Tofu Tank's keyboard on "hello biscuit".
  test("a draft belongs to its recipient", () => {
    const drafts = messageDrafts();
    expect(drafts.open("biscuit")).toBe("");
    drafts.done("biscuit", "hello biscuit", false);
    expect(drafts.open("tofu")).toBe("");
    expect(drafts.open("biscuit")).toBe("hello biscuit");
    drafts.done("biscuit", "hello biscuit", true);
    expect(drafts.open("biscuit")).toBe("");
  });
});
