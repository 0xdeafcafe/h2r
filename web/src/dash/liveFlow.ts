// The ACCOUNT, FRIENDS and MESSAGES screens' states on the Live Today level
// (docs/live/web/xdash/account.md, friends.md): which state shows, what its bars, marks,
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
import { confirmText, signInLabel, signInMeta, signInRows, viaText, type SignIn } from "../state/signins";

/** A state of the level. `lit` is the row the highlight lands on when the
 *  state is entered (a row's key, an action's id, a message's id). */
export type LiveState =
  | { kind: "account"; lit?: AccountActionId }
  | { kind: "signins"; lit?: string }
  | { kind: "friends"; lit?: string }
  | { kind: "friend"; key: string; lit?: FriendActionId }
  | { kind: "game"; key: string; lit?: FriendActionId }
  | { kind: "messages"; lit?: number }
  | { kind: "message"; id: number; lit?: MessageActionId };

export type MessageActionId = "reply" | "delete" | "record" | "join" | "decline" | "block";
export type AccountActionId = "code" | "signins" | "switch" | "signout";

/** What the states read: the friends rows (friendsModel.ts friendsRows), the
 *  action context, the mailbox (newest first) and the open sessions; for
 *  ACCOUNT the message of the day's header, and for SIGNED IN where the
 *  account is signed in (null while it is read, "error" when it can't be). */
export interface LiveData {
  rows: readonly FriendRow[];
  ctx: FriendCtx;
  mail: readonly MailboxItem[];
  /** The clock, ms. */
  now: number;
  motd?: string | null;
  signins?: readonly SignIn[] | null | "error";
}

/** One bar of a state: its key (stable across data changes), word and mark. */
export interface LiveBar { key: string; word: string; mark: LiveMark | null }

/** A state as drawn: the pocket word, the bars, the message area for each
 *  bar (`detail[i]` while bar i is lit; `cut` long texts with "…", or let
 *  the message's own state scroll them), the status lines or none, and the
 *  bar lit on entry. `id` names the state: a change of it crossfades. */
export interface LiveView {
  id: string;
  pocket: "LIVE" | "FRIENDS" | "MESSAGES";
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

/** ACCOUNT's four bars, top to bottom (account-page decisions, after sheet
 * 2: the data's four bars, LiveToday.xap's menu, with our words). */
export const ACCOUNT_BARS: readonly { id: AccountActionId; word: string }[] = [
  { id: "code", word: "SIGN-IN CODE" },
  { id: "signins", word: "SIGNED IN" },
  { id: "switch", word: "SWITCH ACCOUNT" },
  { id: "signout", word: "SIGN OUT" },
];

/** The message area with no message of the day: retail fills it with its
 * DEFAULT MOTD TEXT [data] (LiveToday.xap:325, 486), "Welcome to Xbox Live."
 * on the data render; ours names this service [by-eye]. */
export const DEFAULT_MOTD = "Welcome to H2 Live.";

/** SIGNED IN's last bar (account-page decision 2). */
export const SIGN_OUT_OTHERS = "SIGN OUT ALL OTHERS";

/** SIGNED IN while the list is read, or when it can't be [by-eye]. */
export const SIGNINS_WAIT = { word: "LOOKING", detail: "Looking for where you're signed in." } as const;
export const SIGNINS_ERROR = { word: "UNAVAILABLE", detail: "Couldn't read where you're signed in. Try again later." } as const;

const sentence = (s: string) => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);

/** A sign-in's bar: THIS BROWSER, the device's own name as the server gives
 *  it (as the List shows gamertags), else its kind upper case (HALO 2, A
 *  BROWSER); the last bar SIGN OUT ALL OTHERS (design.md "SIGNED IN"). */
export function signInWord(s: SignIn): string {
  if (s.current || !s.name) return signInLabel(s).toUpperCase();
  return s.name;
}

/** A sign-in's message area: its name, when it was last used and how it
 *  signed in (sheet 3 tile 3: "Chrome on Windows / Used 3 h ago / Signed in
 *  with a code"); the last bar's what it does and how many. */
export function signInDetail(s: SignIn | null, others: number, now: number): string {
  if (!s) return [`Signs out every browser and copy of Halo 2 but this one.`, sentence(others === 1 ? "1 other" : `all ${others} others`)].join("\n");
  return [sentence(signInLabel(s)), sentence(signInMeta(s, now)), sentence(viaText(s.via))].filter(Boolean).join("\n");
}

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
    case "account": {
      // The message of the day in the message area for every bar, as the
      // data does (LiveToday.xap:480-486); the friend panel's live counts.
      const motd = data.motd?.trim() || DEFAULT_MOTD;
      return { id: "account", pocket: "LIVE", bars: actionBars(ACCOUNT_BARS), detail: ACCOUNT_BARS.map(() => motd), scroll: false, status: liveStatus(data), lit: at(ACCOUNT_BARS.findIndex((b) => b.id === state.lit)) };
    }
    case "signins": {
      const list = data.signins;
      if (!list || list === "error") {
        const w = list === "error" ? SIGNINS_ERROR : SIGNINS_WAIT;
        return { id: "signins", pocket: "LIVE", bars: [{ key: "none", word: w.word, mark: null }], detail: [w.detail], scroll: false, status: null, lit: 0 };
      }
      const others = list.filter((s) => !s.current).length;
      const rows = signInRows([...list], data.now);
      const bars = rows.map((r) => {
        const s = list.find((x) => x.kid === r.key);
        return { key: r.key, word: s ? signInWord(s) : SIGN_OUT_OTHERS, mark: null };
      });
      const detail = rows.map((r) => signInDetail(list.find((x) => x.kid === r.key) ?? null, others, data.now));
      return { id: "signins", pocket: "LIVE", bars, detail, scroll: false, status: null, lit: at(bars.findIndex((b) => b.key === state.lit)) };
    }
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
  | { kind: "mail"; id: MessageActionId; item: MailboxItem }
  | { kind: "account"; id: AccountActionId }
  /** Sign a sign-in out (`key` a kid, or OTHERS_KEY), asking `ask` first
   *  (NO lit); `here` is this browser's own, which signs out and flies home. */
  | { kind: "signout"; key: string; ask: string; here: boolean };

export function livePick(state0: LiveState, index: number, data: LiveData): LivePick {
  const state = liveResolve(state0, data);
  switch (state.kind) {
    case "account": {
      const b = ACCOUNT_BARS[index];
      if (!b) return { kind: "none" };
      return b.id === "signins" ? { kind: "state", to: { kind: "signins" } } : { kind: "account", id: b.id };
    }
    case "signins": {
      const list = data.signins;
      if (!list || list === "error") return { kind: "none" };
      const row = signInRows([...list], data.now)[index];
      if (!row) return { kind: "none" };
      const s = list.find((x) => x.kid === row.key);
      return { kind: "signout", key: row.key, ask: confirmText(row, s), here: !!s?.current };
    }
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
    case "account": case "friends": case "messages": return "menu";
    case "signins": return { kind: "account", lit: "signins" };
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

/** The message keyboard's drafts, one per recipient's XUID: the keyboard
 *  opens on that recipient's own draft (else empty, never another's), a
 *  refused send keeps its text there for another try, and a sent one
 *  clears it. */
export function messageDrafts() {
  const drafts = new Map<string, string>();
  return {
    open: (to: string): string => drafts.get(to) ?? "",
    /** A send's end: `ok` clears the draft, a refusal keeps `text`. */
    done: (to: string, text: string, ok: boolean) => { if (ok) drafts.delete(to); else drafts.set(to, text); },
  };
}

/** The route of a state: `/dash/account`, `/dash/account/signins`,
 *  `/dash/friends`, `/dash/friends/<gamertag>`, `/dash/messages`,
 *  `/dash/messages/<id>`. The HALO 2 state keeps its friend's route. */
export function livePath(state: LiveState, data: Pick<LiveData, "rows">): string {
  switch (state.kind) {
    case "account": return "/dash/account";
    case "signins": return "/dash/account/signins";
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
export function liveFromPath(section: "account" | "friends" | "messages", tag: string | undefined, data: Pick<LiveData, "rows" | "mail">): LiveState {
  if (section === "account") return tag === "signins" ? { kind: "signins" } : { kind: "account" };
  if (section === "messages") {
    const id = tag ? Number(tag) : NaN;
    return Number.isInteger(id) && data.mail.some((m) => m.id === id) ? { kind: "message", id } : { kind: "messages" };
  }
  if (!tag) return { kind: "friends" };
  const t = tag.toLowerCase();
  const row = data.rows.find((r) => r.kind !== "add" && r.word.toLowerCase() === t);
  return row ? { kind: "friend", key: row.key } : { kind: "friends" };
}

/** The highlight as drawn: the state's id, its bars' keys, the bar lit, and
 *  whether a key, wheel, arrow or pointer has moved it in this state. */
export interface LiveLit { id: string; keys: readonly string[]; selected: number; moved: boolean }

/** The bar lit when `v` is drawn over `prev`. On a new state, and until the
 *  highlight is moved in it, the view's own `lit`: its entry row, found by
 *  key each time (the friend B came back from, a new request), else the
 *  first row, so rows landing or re-sorting under an untouched highlight
 *  never leave it on ADD FRIEND or a stranger. Once moved, the same key
 *  wherever the rows put it (presence re-sorts them), else `lit`. */
export function liveLit(prev: LiveLit | null, v: Pick<LiveView, "id" | "bars" | "lit">): number {
  if (!prev || prev.id !== v.id || !prev.moved) return v.lit;
  const key = prev.keys[prev.selected];
  const kept = key === undefined ? -1 : v.bars.findIndex((b) => b.key === key);
  return kept < 0 ? v.lit : kept;
}

/** The bar A picks: the lit key's place in the view as it is now, else the
 *  lit bar's index (the drawn rows and the data agree but for a re-sort
 *  between them, which the key survives). */
export function livePickIndex(v: Pick<LiveView, "bars"> | null, key: string | undefined, index: number): number {
  const i = v && key !== undefined ? v.bars.findIndex((b) => b.key === key) : -1;
  return i < 0 ? index : i;
}

/** Whether a pointer event at (x, y) moved the pointer since `last`: a bar
 *  drawn anew under a resting pointer gets a pointerenter without a move,
 *  which isn't the player pointing at it. */
export function pointerMoved(last: { x: number; y: number } | null, x: number, y: number): boolean {
  return !last || last.x !== x || last.y !== y;
}

const sameState = (a: LiveState, b: LiveState) => JSON.stringify(a) === JSON.stringify(b);

/** The state the route says, for the route's effect (Dashboard.tsx), or null
 *  to keep `current`: when `current` already says `path`, or the route gives
 *  `current` again. Some routes never read back as themselves (a tag in
 *  other letter case, a gamertag or message id the data lacks, an address
 *  the router hasn't written yet), so the answer is a fixed point: once
 *  applied, the next call gives null and the effect settles. */
export function liveFollow(current: LiveState, route: { section: "account" | "friends" | "messages"; tag: string | undefined; path: string }, data: Pick<LiveData, "rows" | "mail">): LiveState | null {
  if (livePath(current, data) === route.path) return null;
  const next = liveFromPath(route.section, route.tag, data);
  return sameState(next, current) ? null : next;
}
