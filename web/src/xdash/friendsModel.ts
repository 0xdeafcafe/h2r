// The FRIENDS screen's model: the rows of the friends list, the words of
// the message area, the action bars for each row, and the three status
// lines. Pure (no three.js, no DOM, no fetch); the screen draws it
// (docs/live/web/xdash/friends.md).
//
// The row order and the marks are the owner's decisions. The detail
// lines' wording is ours, by-eye: retail's message area has no friends
// data to copy.

import type { FriendRequest, FriendsDoc } from "../api/social";
import { ago } from "../lib/format";
import { friendSession } from "../lib/join";
import { gametype, mapName, seats, type Session } from "../lib/sessions";

export type FriendRowKind = "request" | "playing" | "online" | "away" | "offline" | "outgoing" | "add";

/** The Live Today friend panel's own icons, by the row's mark: request is
 *  Icon_03, online Icon_02, invite Icon_01 (owner's decision F2(a)). */
export type FriendMark = "invite" | "online" | "request";

export interface FriendRow {
  kind: FriendRowKind;
  key: string;
  /** The gamertag as the server writes it; "ADD FRIEND" for the add row. */
  word: string;
  mark: FriendMark | null;
  xuid?: string;
  /** The friend's game, when they are in one (playing rows). */
  gameId?: string;
  /** The message area's lines, top to bottom. */
  detail: string[];
  /** When the two became friends (friends only), ISO. */
  friendsSince?: string;
}

/** A friend's own state adds "Friends since 3/2/2026" to the row's detail
 *  (design.md "A friend, a request"); nothing when the date is unknown. */
export function friendSinceLine(row: FriendRow): string | null {
  const t = row.friendsSince ? Date.parse(row.friendsSince) : NaN;
  if (!Number.isFinite(t)) return null;
  const d = new Date(t);
  return `Friends since ${d.getMonth() + 1}/${d.getDate()}/${d.getFullYear()}`;
}

/** What the screen knows of a friend's presence: the live account state
 *  when the stream has it, else the friends document's (the caller folds
 *  the two, as `friendPresence` in `stats/clanBits.tsx` does). */
export interface PresenceInfo {
  kind: "playing" | "online" | "away" | "offline";
  game_id: string | null;
  /** When the state began, if known. */
  since?: string | null;
  /** When the account was last online, if known. */
  last_seen?: string | null;
}

export type PresenceOf = (xuid: string) => PresenceInfo;

const byWord = (a: FriendRow, b: FriendRow) => a.word.localeCompare(b.word, undefined, { sensitivity: "base" });

const when = (iso: string | null | undefined, now: number) => (iso && Number.isFinite(Date.parse(iso)) ? ago(iso, now) : null);

/** The session a friend is in (hosting or playing), whether or not it can
 *  be joined; null when none or when two hosts both claim them. */
function sessionOf(sessions: readonly Session[], xuid: string): Session | null {
  const m = sessions.filter((s) => s.state === "open" && (s.host_xuid === xuid || Object.hasOwn(s.players, xuid)));
  return m.length === 1 ? m[0]! : null;
}

function playingDetail(word: string, s: Session | null, now: number): string[] {
  const out = [word, "Playing Halo 2"];
  if (!s) return out;
  if (s.map || s.name || s.variant) out.push(`${mapName(s)}, ${gametype(s)}`);
  const since = s.since ? Date.parse(s.since) : NaN;
  const { filled, max } = seats(s);
  const parts: string[] = [];
  if (Number.isFinite(since)) parts.push(`${Math.max(0, Math.floor((now - since) / 60000))} min in`);
  if (max > 0) parts.push(`${filled} of ${max} players`);
  if (parts.length) out.push(parts.join(", "));
  return out;
}

/** The friends list's rows, top to bottom: requests to you (newest first),
 *  friends playing, online, away, offline, your outgoing requests, then
 *  ADD FRIEND (the only row when there is nothing else). `sessions` (the
 *  open ones, when known) fill a playing friend's detail. */
export function friendsRows(doc: FriendsDoc, presence: PresenceOf, now: number, sessions: readonly Session[] = []): FriendRow[] {
  const request = (r: FriendRequest): FriendRow => {
    const sent = when(r.at, now);
    return {
      kind: "request", key: "in:" + r.xuid, word: r.gamertag, mark: "request", xuid: r.xuid,
      detail: [r.gamertag, "Wants to be your friend", ...(sent ? [`Sent ${sent}`] : [])],
    };
  };
  const incoming = [...doc.requests_in]
    .sort((a, b) => (Date.parse(b.at) || 0) - (Date.parse(a.at) || 0))
    .map(request);

  const groups: Record<"playing" | "online" | "away" | "offline", FriendRow[]> = { playing: [], online: [], away: [], offline: [] };
  for (const f of doc.friends) {
    const p = presence(f.xuid);
    const kind = p.kind;
    const row: FriendRow = { kind, key: "f:" + f.xuid, word: f.gamertag, mark: kind === "offline" ? null : "online", xuid: f.xuid, detail: [], ...(f.friends_since ? { friendsSince: f.friends_since } : {}) };
    if (kind === "playing") {
      if (p.game_id) row.gameId = p.game_id;
      row.detail = playingDetail(f.gamertag, sessionOf(sessions, f.xuid), now);
    } else if (kind === "offline") {
      const seen = when(p.last_seen, now);
      row.detail = [f.gamertag, "Offline", ...(seen ? [`Last seen ${seen}`] : [])];
    } else {
      const since = when(p.since, now);
      row.detail = [f.gamertag, kind === "away" ? "Away" : "Online", ...(since ? [`Since ${since}`] : [])];
    }
    groups[kind].push(row);
  }

  const outgoing: FriendRow[] = doc.requests_out.map((r) => {
    const sent = when(r.at, now);
    return {
      kind: "outgoing", key: "out:" + r.xuid, word: r.gamertag, mark: null, xuid: r.xuid,
      detail: [r.gamertag, sent ? `Request sent ${sent}` : "Request sent", "No answer yet"],
    };
  });
  const add: FriendRow = { kind: "add", key: "add", word: "ADD FRIEND", mark: null, detail: ["Send a friend request to a gamertag."] };

  return [
    ...incoming,
    ...groups.playing.sort(byWord), ...groups.online.sort(byWord), ...groups.away.sort(byWord),
    ...groups.offline.sort(byWord),
    ...outgoing.sort(byWord),
    add,
  ];
}

// ---------- actions ----------

/** An action bar's id. */
export type FriendActionId =
  | "join" | "invite" | "message" | "game" | "remove"
  | "accept" | "decline" | "cancel"
  | "watch" | "record";

export interface FriendAction { id: FriendActionId; word: string }

export interface FriendCtx {
  /** The open sessions, as the sessions store holds them. */
  sessions: readonly Session[];
  /** The signed-in account's XUID. */
  viewer: string;
  /** Whether the signed-in account has presence (its game is signed in to
   *  Live): the server takes an invite only then. Absent: unknown, taken as no. */
  viewerOnline?: boolean;
}

const act = (id: FriendActionId, word: string): FriendAction => ({ id, word });
const GAME = act("game", "HALO 2");

/** The open session the viewer can invite to: the one it hosts. The server
 *  takes a `GameInviteSent` only from the signed-in host of an open session
 *  (live-server/src/mailbox.rs:72-78), and the game itself invites only to
 *  its own advertised lobby (live-hle/src/state.rs `invite_to_lobby`,
 *  sessions.rs `lobby_id`), so the party leader invites, whatever the
 *  party's privacy: invitations pass every visibility
 *  (docs/live/live-custom-games.md §1, "Invitations keep working whatever
 *  the visibility"). Null when it hosts none, or two. */
export function hostedSession(ctx: FriendCtx): Session | null {
  if (!ctx.viewerOnline) return null;
  const m = ctx.sessions.filter((s) => s.state === "open" && s.host_xuid === ctx.viewer);
  return m.length === 1 ? m[0]! : null;
}

/** INVITE TO GAME on a friend: while the viewer hosts an open session the
 *  friend isn't in (F5). */
export function canInvite(row: FriendRow, ctx: FriendCtx): boolean {
  const s = row.xuid ? hostedSession(ctx) : null;
  return !!s && s.host_xuid !== row.xuid && !Object.hasOwn(s.players, row.xuid!);
}

/** The bars for a row's own state; a friend's own actions stay on the
 *  friend and the game's are under HALO 2 (`gameActions`, the owner's
 *  decision F4 (a)). */
export function friendActions(row: FriendRow, ctx: FriendCtx): FriendAction[] {
  const invite = canInvite(row, ctx) ? [act("invite", "INVITE TO GAME")] : [];
  switch (row.kind) {
    case "playing": {
      const join = row.xuid && friendSession([...ctx.sessions], row.xuid, ctx.viewer) ? [act("join", "JOIN GAME")] : [];
      return [...join, ...invite, act("message", "SEND MESSAGE"), GAME, act("remove", "REMOVE FRIEND")];
    }
    case "online": case "away": case "offline":
      return [...invite, act("message", "SEND MESSAGE"), GAME, act("remove", "REMOVE FRIEND")];
    case "request": return [act("accept", "ACCEPT"), act("decline", "DECLINE"), GAME];
    case "outgoing": return [act("cancel", "CANCEL REQUEST"), GAME];
    case "add": return [];
  }
}

/** The HALO 2 sub-state's bars: WATCH GAME when the friend is in a game
 *  the stats pages can show, SERVICE RECORD always. */
export function gameActions(row: FriendRow, _ctx: FriendCtx): FriendAction[] {
  const watch = row.kind === "playing" && row.gameId ? [act("watch", "WATCH GAME")] : [];
  return [...watch, act("record", "SERVICE RECORD")];
}

// ---------- the status lines ----------

export interface FriendCounts {
  /** Pending game invitations only (owner's decision M2). */
  invites: number;
  /** Friends playing, online or away. */
  friendsOnline: number;
  /** Friend requests to you. */
  requests: number;
}

/** The counts for the panel, from the rows and the pending invite count. */
export function friendCounts(rows: readonly FriendRow[], invites: number): FriendCounts {
  return {
    invites,
    friendsOnline: rows.filter((r) => r.kind === "playing" || r.kind === "online" || r.kind === "away").length,
    requests: rows.filter((r) => r.kind === "request").length,
  };
}

/** The three status lines (Text_FRIENDS_01 to _03), 0 written as a number. */
export function friendPanel(c: FriendCounts): [string, string, string] {
  return [
    `${c.invites} Game Invitation${c.invites === 1 ? "" : "s"}`,
    `${c.friendsOnline} ${c.friendsOnline === 1 ? "Friend" : "Friends"} Online`,
    `${c.requests} Friend Request${c.requests === 1 ? "" : "s"}`,
  ];
}
