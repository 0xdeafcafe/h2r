// The FRIENDS and MESSAGES screens' states on the Live Today level
// (docs/live/web/xdash/friends.md): which state shows, what its bars, marks,
// message area and status lines say, where A and B go. Pure (no three.js,
// DOM or fetch): Dashboard.tsx runs the actions and XdashMenu.tsx draws the
// view on the level (src/xdash/live.ts).
//
// The states are the owner's decisions K, F1-F5, M1-M3 and Q7
// (friends-design open-questions.md "Decided"); the message area's words for
// a message are ours (by-eye), as retail's online dashboard isn't in our set.

import type { MailboxItem } from "../api/mailbox";
import { gametype, mapName, seats, type Session } from "../lib/sessions";
import { friendActions, friendCounts, friendPanel, friendSinceLine, gameActions, type FriendAction, type FriendActionId, type FriendCtx, type FriendRow } from "../xdash/friendsModel";
import type { LiveMark } from "../xdash/live";

/** A state of the level. `lit` is the row the highlight lands on when the
 *  state is entered (a row's key, an action's id, a message's id). */
export type LiveState =
  | { kind: "friends"; lit?: string }
  | { kind: "friend"; key: string; lit?: FriendActionId }
  | { kind: "game"; key: string; lit?: FriendActionId }
  | { kind: "messages"; lit?: number }
  | { kind: "message"; id: number; lit?: MessageActionId };

export type MessageActionId = "reply" | "delete" | "record" | "join" | "decline" | "block";

/** What the states read: the friends rows (friendsModel.ts friendsRows), the
 *  action context, the mailbox (newest first) and the open sessions. */
export interface LiveData {
  rows: readonly FriendRow[];
  ctx: FriendCtx;
  mail: readonly MailboxItem[];
  /** The clock, ms. */
  now: number;
}

/** One bar of a state: its key (stable across data changes), word and mark. */
export interface LiveBar { key: string; word: string; mark: LiveMark | null }

/** A state as drawn: the pocket word, the bars, the message area for each
 *  bar (`detail[i]` while bar i is lit; `cut` long texts with "…", or let
 *  the message's own state scroll them), the status lines or none, and the
 *  bar lit on entry. `id` names the state: a change of it crossfades. */
export interface LiveView {
  id: string;
  pocket: "FRIENDS" | "MESSAGES";
  bars: LiveBar[];
  detail: string[];
  scroll: boolean;
  status: [string, string, string] | null;
  lit: number;
}

/** The empty mailbox's one bar and its words (design.md "MESSAGES"; the
 *  Games screen's rule for an empty list, games.ts `emptySlot`). */
export const NONE_YET = "NONE YET";
export const NO_MESSAGES = "No messages. Friends' messages and game invitations come here.";

/** A message's age, from Unix seconds: "5 min ago", "2 h ago", "3 d ago"
 *  (design.md's own wording, by-eye). */
export function sentAgo(sentAt: number, now: number): string {
  const s = Math.max(0, now / 1000 - sentAt);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}

const sessionById = (sessions: readonly Session[], id: string) => sessions.find((s) => s.session_id === id) ?? null;

/** The message area for a mailbox item: "Cortana, 2 h ago" and the text; an
 *  invitation's game, map and players when its session is known. */
export function mailDetail(item: MailboxItem, data: Pick<LiveData, "now" | "ctx">): string {
  const head = `${item.gamertag}, ${sentAgo(item.sentAt, data.now)}`;
  if (item.kind === "text") return `${head}\n${item.text}`;
  const s = sessionById(data.ctx.sessions, item.sessionId);
  const lines = [head, "Invites you to a game of Halo 2"];
  if (s) {
    lines.push(`${mapName(s)}, ${gametype(s)}`);
    const { filled, max } = seats(s);
    if (max > 0) lines.push(`${filled} of ${max} players`);
  }
  return lines.join("\n");
}

/** A mailbox item's bars in its own state (design.md "MESSAGES"). */
export function messageActions(item: MailboxItem): { id: MessageActionId; word: string }[] {
  return item.kind === "text"
    ? [{ id: "reply", word: "REPLY" }, { id: "delete", word: "DELETE" }, { id: "record", word: "SERVICE RECORD" }]
    : [{ id: "join", word: "JOIN GAME" }, { id: "decline", word: "DECLINE" }, { id: "block", word: "BLOCK" }];
}

const rowOf = (data: LiveData, key: string) => data.rows.find((r) => r.key === key) ?? null;
const itemOf = (data: LiveData, id: number) => data.mail.find((m) => m.id === id) ?? null;
const at = (i: number) => Math.max(0, i);

/** The state as it can still be shown: a friend or message gone from the
 *  data (removed, accepted, deleted) falls back to its list. */
export function liveResolve(state: LiveState, data: LiveData): LiveState {
  if ((state.kind === "friend" || state.kind === "game") && !rowOf(data, state.key)) return { kind: "friends" };
  if (state.kind === "friend" && rowOf(data, state.key)?.kind === "add") return { kind: "friends", lit: "add" };
  if (state.kind === "message" && !itemOf(data, state.id)) return { kind: "messages" };
  return state;
}

/** The friend panel's three lines from the data (friendsModel.ts
 *  friendPanel): invitations are pending game invites only (M2). */
export function liveStatus(data: LiveData): [string, string, string] {
  return friendPanel(friendCounts(data.rows, data.mail.filter((m) => m.kind === "invite").length));
}

/** A friend's detail under "Halo 2" in the HALO 2 state: a playing friend's
 *  "Playing Halo 2" and map line read "Playing Lockout, Team Slayer" (sheet 5
 *  tile 3); others keep their lines. */
function gameLines(row: FriendRow): string[] {
  if (row.kind !== "playing") return row.detail.slice(1);
  const [, , third, ...more] = row.detail;
  if (third === undefined) return ["Playing"];
  return /min in|players$/.test(third) ? ["Playing", third, ...more] : [`Playing ${third}`, ...more];
}

const actionBars =(acts: readonly { id: string; word: string }[]): LiveBar[] => acts.map((a) => ({ key: a.id, word: a.word, mark: null }));

/** The view of `state` (resolved first). */
export function liveView(state0: LiveState, data: LiveData): LiveView {
  const state = liveResolve(state0, data);
  switch (state.kind) {
    case "friends": {
      const bars = data.rows.map((r) => ({ key: r.key, word: r.word, mark: r.mark }));
      return { id: "friends", pocket: "FRIENDS", bars, detail: data.rows.map((r) => r.detail.join("\n")), scroll: false, status: liveStatus(data), lit: at(bars.findIndex((b) => b.key === state.lit)) };
    }
    case "friend": case "game": {
      const row = rowOf(data, state.key)!;
      const acts: FriendAction[] = state.kind === "friend" ? friendActions(row, data.ctx) : gameActions(row, data.ctx);
      // The HALO 2 state keeps the friend's detail with "Halo 2" its second line (F4 (a)).
      // A playing friend's "Playing Halo 2" then reads "Playing <map, game type>" (sheet 5 tile 3).
      const since = friendSinceLine(row);
      const lines = state.kind === "game" ? [row.detail[0] ?? row.word, "Halo 2", ...gameLines(row)] : since ? [...row.detail, since] : row.detail;
      const text = lines.join("\n");
      return { id: `${state.kind}:${state.key}`, pocket: "FRIENDS", bars: actionBars(acts), detail: acts.map(() => text), scroll: false, status: null, lit: at(acts.findIndex((a) => a.id === state.lit)) };
    }
    case "messages": {
      if (!data.mail.length) return { id: "messages", pocket: "MESSAGES", bars: [{ key: "none", word: NONE_YET, mark: null }], detail: [NO_MESSAGES], scroll: false, status: liveStatus(data), lit: 0 };
      const bars = data.mail.map((m) => ({ key: String(m.id), word: m.gamertag, mark: m.kind === "invite" ? ("invite" as const) : null }));
      return { id: "messages", pocket: "MESSAGES", bars, detail: data.mail.map((m) => mailDetail(m, data)), scroll: false, status: liveStatus(data), lit: at(bars.findIndex((b) => b.key === String(state.lit))) };
    }
    case "message": {
      const item = itemOf(data, state.id)!;
      const acts = messageActions(item);
      const text = mailDetail(item, data);
      return { id: `message:${item.id}`, pocket: "MESSAGES", bars: actionBars(acts), detail: acts.map(() => text), scroll: true, status: null, lit: at(acts.findIndex((a) => a.id === state.lit)) };
    }
  }
}

/** What A on bar `index` of `state` does. */
export type LivePick =
  | { kind: "none" }
  | { kind: "state"; to: LiveState }
  | { kind: "add" }
  | { kind: "friend"; id: FriendActionId; row: FriendRow }
  | { kind: "mail"; id: MessageActionId; item: MailboxItem };

export function livePick(state0: LiveState, index: number, data: LiveData): LivePick {
  const state = liveResolve(state0, data);
  switch (state.kind) {
    case "friends": {
      const row = data.rows[index];
      if (!row) return { kind: "none" };
      return row.kind === "add" ? { kind: "add" } : { kind: "state", to: { kind: "friend", key: row.key } };
    }
    case "friend": case "game": {
      const row = rowOf(data, state.key)!;
      const a = (state.kind === "friend" ? friendActions(row, data.ctx) : gameActions(row, data.ctx))[index];
      if (!a) return { kind: "none" };
      if (a.id === "game") return { kind: "state", to: { kind: "game", key: row.key } };
      return { kind: "friend", id: a.id, row };
    }
    case "messages": {
      const item = data.mail[index];
      return item ? { kind: "state", to: { kind: "message", id: item.id } } : { kind: "none" };
    }
    case "message": {
      const item = itemOf(data, state.id)!;
      const a = messageActions(item)[index];
      return a ? { kind: "mail", id: a.id, item } : { kind: "none" };
    }
  }
}

/** Where B goes: a list flies back to the main menu; a friend or message
 *  goes back to its list on its row; the HALO 2 state back to the friend
 *  with HALO 2 lit (F4 (a)). */
export function liveBack(state0: LiveState, data: LiveData): LiveState | "menu" {
  const state = liveResolve(state0, data);
  switch (state.kind) {
    case "friends": case "messages": return "menu";
    case "friend": return { kind: "friends", lit: state.key };
    case "game": return { kind: "friend", key: state.key, lit: "game" };
    case "message": return { kind: "messages", lit: state.id };
  }
}

/** What the notifications compare: the pending invitations' ids, the
 *  requests to you, and the friends online (playing, online or away). */
export interface NotifySnapshot { invites: readonly number[]; requests: readonly string[]; online: readonly string[] }

/** The snapshot of the dashboard's data (owner's decision M3: sounds and
 *  live counts, no toast). */
export function notifySnapshot(data: Pick<LiveData, "rows" | "mail">): NotifySnapshot {
  return {
    invites: data.mail.filter((m) => m.kind === "invite").map((m) => m.id),
    requests: data.rows.filter((r) => r.kind === "request").map((r) => r.xuid!),
    online: data.rows.filter((r) => r.kind === "playing" || r.kind === "online" || r.kind === "away").map((r) => r.xuid!),
  };
}

export type NotifyKind = "invite" | "request" | "online" | "offline";

/** The sounds between two snapshots, at most one of each: a new invitation,
 *  a new request, a friend come online, a friend gone offline (retail's
 *  OnGameInvite, OnFriendRequest, OnFriendOnline, OnFriendOffline). None
 *  against no earlier snapshot (`prev` null: the data's first read), so a
 *  page load stays quiet. */
export function notifyCues(prev: NotifySnapshot | null, next: NotifySnapshot): NotifyKind[] {
  if (!prev) return [];
  const added = <T>(a: readonly T[], b: readonly T[]) => b.some((x) => !a.includes(x));
  const out: NotifyKind[] = [];
  if (added(prev.invites, next.invites)) out.push("invite");
  if (added(prev.requests, next.requests)) out.push("request");
  if (added(prev.online, next.online)) out.push("online");
  if (added(next.online, prev.online)) out.push("offline");
  return out;
}

/** The questions, AskQuestion with NO lit (design.md "A friend, a request"). */
export const ASK = {
  remove: (tag: string) => `Remove ${tag} from your friends?`,
  decline: (tag: string) => `Decline ${tag}'s friend request?`,
  cancel: (tag: string) => `Cancel your friend request to ${tag}?`,
  delete: (tag: string) => `Delete this message from ${tag}?`,
  block: (tag: string) => `Block game invitations from ${tag}?`,
} as const;

/** The keyboard's titles (ShowKeyboard's title line). */
export const KEYBOARD_TITLE = {
  add: "ADD FRIEND",
  message: (tag: string) => `MESSAGE ${tag.toUpperCase()}`,
} as const;

/** The route of a state: `/dash/friends`, `/dash/friends/<gamertag>`,
 *  `/dash/messages`, `/dash/messages/<id>`. The HALO 2 state keeps its
 *  friend's route. */
export function livePath(state: LiveState, data: Pick<LiveData, "rows">): string {
  switch (state.kind) {
    case "friends": return "/dash/friends";
    case "messages": return "/dash/messages";
    case "message": return `/dash/messages/${state.id}`;
    case "friend": case "game": {
      const row = data.rows.find((r) => r.key === state.key);
      return row ? `/dash/friends/${encodeURIComponent(row.word)}` : "/dash/friends";
    }
  }
}

/** A route's state: the section and the tag (a gamertag, matched without
 *  case, or a message id). Unknown tags give the list. */
export function liveFromPath(section: "friends" | "messages", tag: string | undefined, data: Pick<LiveData, "rows" | "mail">): LiveState {
  if (section === "messages") {
    const id = tag ? Number(tag) : NaN;
    return Number.isInteger(id) && data.mail.some((m) => m.id === id) ? { kind: "message", id } : { kind: "messages" };
  }
  if (!tag) return { kind: "friends" };
  const t = tag.toLowerCase();
  const row = data.rows.find((r) => r.kind !== "add" && r.word.toLowerCase() === t);
  return row ? { kind: "friend", key: row.key } : { kind: "friends" };
}
