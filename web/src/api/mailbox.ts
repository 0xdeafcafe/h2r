// The signed-in account's mailbox on the wire (docs/live/live-server/api/live-api-social.md,
// "Game-invite mailboxes" and "Text messages"): the read document, defensive
// mapping of what the server sends, and the event payloads the account
// writes. Signing and sending are in state/sign.ts; the fold of stream events
// is state/mailbox-model.ts and the reactive store state/mailbox.ts.
// A game invite is sent as the host of the open session (mailboxWrites.invite).

import type { ServerTarget } from "./server";
import { ApiError } from "./http";
import type { EventWrite } from "./social";
import type { Xuid } from "./types";

/** The longest message text, in characters (live-proto/src/mailbox.rs:12).
 *  The server counts Unicode scalar values; `[...text].length` does too. */
export const TEXT_MAX = 512;
/** Text messages kept per recipient until they delete some
 *  (live-proto/src/mailbox.rs:14); a full box refuses the next with 409
 *  (live-server/src/mailbox.rs:48). */
export const TEXT_BOX_MAX = 100;
/** Pending invitations listed, and kept, per recipient (live-server/src/mailbox.rs:105, :217). */
export const INVITE_BOX_MAX = 100;

/** Event kinds on `mailbox-<xuid>` (live-proto/src/mailbox.rs:5-10). */
export const MAILBOX_EVENT = {
  textSent: "MessageSent",
  textDeleted: "MessageDeleted",
  inviteSent: "GameInviteSent",
  inviteAnswered: "GameInviteAnswered",
} as const;
export const MAILBOX_EVENT_TYPES: ReadonlySet<string> = new Set(Object.values(MAILBOX_EVENT));

/** How the owner answers a game invitation (live-proto/src/mailbox.rs:23-28).
 *  Accept needs the session still open; block also refuses that sender's later invites. */
export type InviteAnswer = "accept" | "decline" | "remove" | "block";

export interface TextItem { kind: "text"; id: number; from: Xuid; gamertag: string; text: string; sentAt: number }
export interface InviteItem { kind: "invite"; id: number; from: Xuid; gamertag: string; sessionId: string; sentAt: number }
/** One thing in the mailbox. `id` is the sent event's log position (both
 *  kinds), `sentAt` is Unix seconds. */
export type MailboxItem = TextItem | InviteItem;

export const mailboxStream = (owner: Xuid) => `mailbox-${owner}`;

/** Whether `text` may be sent (live-proto/src/mailbox.rs:80-85): 1 to
 *  TEXT_MAX characters, not blank, no control characters but newline and tab.
 *  An error in words, or null. */
export function textError(text: string): string | null {
  const n = [...text].length;
  if (n === 0 || !text.trim()) return "write a message first";
  if (n > TEXT_MAX) return `messages fit ${TEXT_MAX} characters`;
  if (/\p{Cc}/u.test(text.replace(/[\n\t]/g, ""))) return "messages can't hold control characters";
  return null;
}

/** `text` cut to `maxChars` characters ending in an ellipsis, for a list;
 *  whole when it fits. Counts code points, so it never splits a surrogate pair. */
export function clip(text: string, maxChars: number): string {
  const cs = [...text];
  if (cs.length <= maxChars) return text;
  return cs.slice(0, Math.max(0, maxChars - 1)).join("").trimEnd() + "…";
}

const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** Newest first; ids are log positions, so higher is newer. */
export const newestFirst = (a: MailboxItem, b: MailboxItem) => b.id - a.id;

/** `GET /v1/accounts/by-xuid/{xuid}/mailbox` (live-server/src/mailbox.rs:193-238):
 *  `{items, messages, next, position}`. `items` are the pending invitations
 *  `{id, from, to, gamertag, session_id, sent_at, answer: null}` and
 *  `messages` the texts `{id, from, to, gamertag, text, sent_at}`, each
 *  newest first and at most 100. Missing lists are empty, junk is dropped,
 *  the result is one list newest first. */
export function normalizeMailbox(body: unknown): MailboxItem[] {
  const o = obj(body) ?? {};
  const out: MailboxItem[] = [];
  for (const v of arr(o.items)) {
    const e = obj(v);
    const id = num(e?.id);
    if (!e || id === null || typeof e.from !== "string" || typeof e.session_id !== "string") continue;
    if (e.answer != null) continue; // the server lists pending ones only
    out.push({ kind: "invite", id, from: e.from.toLowerCase(), gamertag: str(e.gamertag, e.from), sessionId: e.session_id, sentAt: num(e.sent_at) ?? 0 });
  }
  for (const v of arr(o.messages)) {
    const e = obj(v);
    const id = num(e?.id);
    if (!e || id === null || typeof e.from !== "string" || typeof e.text !== "string") continue;
    out.push({ kind: "text", id, from: e.from.toLowerCase(), gamertag: str(e.gamertag, e.from), text: e.text, sentAt: num(e.sent_at) ?? 0 });
  }
  return out.sort(newestFirst);
}

// ---------- event payloads ----------

/** Mailbox events are written by an account onto the recipient's stream
 *  (live-server/src/app.rs:288-292). */
export const mailboxWrites = {
  /** A friend's text to `to` (live-server/src/mailbox.rs:34-50: from is the signer,
   *  the two are friends, the box isn't full). */
  text: (me: Xuid, to: Xuid, text: string): EventWrite => ({ stream: mailboxStream(to), type: MAILBOX_EVENT.textSent, data: { from: me, text } }),
  /** A game invitation to `to`, into the open session `sessionId` the signer
   *  hosts (live-server/src/mailbox.rs:60-110: from is the signer, the
   *  session is open, the signer hosts it and is signed in; not blocked). */
  invite: (me: Xuid, to: Xuid, sessionId: string): EventWrite => ({ stream: mailboxStream(to), type: MAILBOX_EVENT.inviteSent, data: { from: me, session_id: sessionId } }),
  /** The owner deleting the message sent at `messageId` (live-server/src/mailbox.rs:51-59). */
  deleteText: (me: Xuid, messageId: number): EventWrite => ({ stream: mailboxStream(me), type: MAILBOX_EVENT.textDeleted, data: { by: me, message_id: messageId } }),
  /** The owner answering the pending invitation `inviteId` to `sessionId`
   *  (live-server/src/mailbox.rs:112-135; both must match the invite). */
  answerInvite: (me: Xuid, inviteId: number, sessionId: string, answer: InviteAnswer): EventWrite => ({
    stream: mailboxStream(me), type: MAILBOX_EVENT.inviteAnswered, data: { by: me, session_id: sessionId, invite_id: inviteId, answer },
  }),
};

/** A failed mailbox write in words: the common refusals plain, else the server's message. */
export function mailboxErrorText(status: number, fallback: string): string {
  switch (status) {
    case 403: return "you can only message friends, and invite to a game you host";
    case 409: return "that mailbox is full, or the invitation is already pending or gone";
    default: return fallback;
  }
}

// ---------- reads ----------

/** The mailbox reader: `reader` gives a `read` token for the owner; the
 *  server answers 403 to anyone else (live-server/src/mailbox.rs:200). */
export function mailboxApi(t: ServerTarget, reader: () => Promise<string | null>) {
  return {
    read: async (owner: Xuid, signal?: AbortSignal): Promise<MailboxItem[]> => {
      const token = await reader().catch(() => null);
      const headers: Record<string, string> = { accept: "application/json" };
      if (token) headers.authorization = `Bearer ${token}`;
      const r = await fetch(`${t.api}/accounts/by-xuid/${encodeURIComponent(owner)}/mailbox`, { signal, headers });
      if (!r.ok) {
        let code = "http_" + r.status, message = r.statusText;
        try { const b = await r.json(); if (typeof b?.error === "string") { code = b.error; message = b.message ?? message; } } catch { /* not JSON */ }
        throw new ApiError(r.status, code, message);
      }
      return normalizeMailbox(await r.json());
    },
  };
}
