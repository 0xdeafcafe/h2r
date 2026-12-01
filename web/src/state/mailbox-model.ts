// The mailbox's pure folds: stream events on `mailbox-<owner>` applied to
// the owner's list, and the counts the dashboard shows. No Solid, no
// network, so tests import it directly (as social-model.ts does for friends).

import { MAILBOX_EVENT, mailboxStream, newestFirst, type InviteItem, type MailboxItem, type TextItem } from "../api/mailbox";
import type { Xuid } from "../api/types";

/** The subset of a wire event the fold reads. */
export interface MailboxEvent { position: number; stream: string; type: string; at: string; data: unknown }

export interface MailboxState { owner: Xuid; items: MailboxItem[] }

export const emptyMailbox = (owner: Xuid): MailboxState => ({ owner, items: [] });

/** Owner's decision M2: "invitations" are pending game invites only;
 *  "messages" are texts. */
export function mailboxCounts(items: readonly MailboxItem[]): { invitations: number; messages: number } {
  let invitations = 0, messages = 0;
  for (const i of items) { if (i.kind === "invite") invitations++; else messages++; }
  return { invitations, messages };
}

const rec = (v: unknown): Record<string, unknown> => (v && typeof v === "object" ? (v as Record<string, unknown>) : {});
const lower = (v: unknown) => (typeof v === "string" ? v.toLowerCase() : "");
const secs = (at: string) => { const t = Date.parse(at); return Number.isFinite(t) ? Math.floor(t / 1000) : 0; };

/** One stream event applied to the owner's mailbox: a new state, or the
 *  same one when the event is not about this mailbox or changes nothing.
 *  Re-delivery is harmless: an item is keyed by its id (the sent event's log
 *  position), so a second MessageSent or GameInviteSent adds nothing, and a
 *  second deletion or answer finds nothing to remove.
 *  - `MessageSent` adds a text (live-server/src/mailbox.rs:147-160). The
 *    sender sees their own send on the recipient's stream, which is not
 *    their mailbox, so the stream check skips it.
 *  - `MessageDeleted` removes the text `message_id` (:161-166).
 *  - `GameInviteSent` adds a pending invite (:167-183).
 *  - `GameInviteAnswered` removes the pending invite `invite_id`, whatever
 *    the answer (:184-191; the list shows pending ones only, :209-215). */
export function foldMailbox(state: MailboxState, ev: MailboxEvent, tagOf: (x: Xuid) => string = (x) => x): MailboxState {
  if (ev.stream !== mailboxStream(state.owner)) return state;
  const data = rec(ev.data);
  const add = (item: MailboxItem): MailboxState =>
    state.items.some((i) => i.id === item.id) ? state : { ...state, items: [...state.items, item].sort(newestFirst) };
  const drop = (kind: MailboxItem["kind"], id: unknown): MailboxState =>
    typeof id === "number" && state.items.some((i) => i.kind === kind && i.id === id)
      ? { ...state, items: state.items.filter((i) => !(i.kind === kind && i.id === id)) }
      : state;
  switch (ev.type) {
    case MAILBOX_EVENT.textSent: {
      const from = lower(data.from);
      if (!from || typeof data.text !== "string") return state;
      const item: TextItem = { kind: "text", id: ev.position, from, gamertag: tagOf(from), text: data.text, sentAt: secs(ev.at) };
      return add(item);
    }
    case MAILBOX_EVENT.textDeleted: return drop("text", data.message_id);
    case MAILBOX_EVENT.inviteSent: {
      const from = lower(data.from);
      if (!from || typeof data.session_id !== "string") return state;
      const item: InviteItem = { kind: "invite", id: ev.position, from, gamertag: tagOf(from), sessionId: data.session_id, sentAt: secs(ev.at) };
      return add(item);
    }
    case MAILBOX_EVENT.inviteAnswered: return drop("invite", data.invite_id);
    default: return state;
  }
}

/** A re-read replaces the list; the server's copy is the truth. */
export const withItems = (state: MailboxState, items: MailboxItem[]): MailboxState => ({ ...state, items: [...items].sort(newestFirst) });
