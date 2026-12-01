// The mock's mailboxes: the docs/live/live-server/api/live-api-social.md
// "Game-invite mailboxes" and "Text messages" read
// (`GET /v1/accounts/by-xuid/{xuid}/mailbox`, the owner only) and the four
// mailbox events a signed-in account writes through `POST /v1/events`
// (src/api/mailbox.ts `mailboxWrites`), checked as live-server/src/mailbox.rs
// checks them. A web sign-up gets two texts and a game invitation a moment
// after it is made, so FRIENDS and MESSAGES can be walked against the mock.

import type { WireEvent } from "../src/api/types";
import { INVITE_BOX_MAX, MAILBOX_EVENT, mailboxStream, TEXT_BOX_MAX, textError, type InviteAnswer } from "../src/api/mailbox";
import { authorXuid, parseJws } from "../src/state/verify";
import type { Social } from "./social";
import type { World } from "./world";

type Account = World["accounts"] extends Map<string, infer A> ? A : never;
type Reply = { status: number; body: unknown };
/** What the mailbox needs of the sessions: the open ones, by id (mock/sessions.ts). */
type SessionsOf = { all: ReadonlyMap<string, { session_id: string; state: string; host_xuid: string }> };

interface Text { id: number; from: string; to: string; text: string; sent_at: number }
interface Invite { id: number; from: string; to: string; session_id: string; sent_at: number; answer: InviteAnswer | null }

const json = (body: unknown, status = 200): Reply => ({ status, body });
const fail = (status: number, error: string, message: string): Reply => ({ status, body: { error, message } });
const ownerOf = (stream: string) => (stream.startsWith("mailbox-") ? stream.slice("mailbox-".length) : null);
const secondsOf = (at: string) => Math.floor((Date.parse(at) || Date.now()) / 1000);

/** The welcome's texts (ours: sample words for the mock). */
export const WELCOME_TEXTS: ReadonlyArray<[string, string]> = [
  ["Mochi", "Hey, welcome to Live! Want to run some Lockout later?"],
  ["Biscuit", "Saw you sign up. Breakfast Club plays team slayer on weekends, come along."],
];

export class Mailbox {
  private texts = new Map<string, Text[]>();
  private invites = new Map<string, Invite[]>();
  /** Who each owner has blocked from inviting them. */
  private blocked = new Map<string, Set<string>>();

  constructor(private world: World, private social: Pick<Social, "friendsOf">, private sessions: SessionsOf) {}

  private tagOf = (x: string) => this.world.accounts.get(x)?.gamertag ?? x;
  private textsOf = (x: string) => this.texts.get(x) ?? [];
  private invitesOf = (x: string) => this.invites.get(x) ?? [];
  private open = (id: string) => this.sessions.all.get(id)?.state === "open";

  /** Folds one appended mailbox event into the boxes. */
  fold(ev: WireEvent) {
    const owner = ownerOf(ev.stream);
    if (!owner) return;
    const d = (ev.data ?? {}) as Record<string, unknown>;
    switch (ev.type) {
      case MAILBOX_EVENT.textSent:
        this.texts.set(owner, [...this.textsOf(owner), { id: ev.position, from: String(d.from), to: owner, text: String(d.text), sent_at: secondsOf(ev.at) }]);
        break;
      case MAILBOX_EVENT.textDeleted:
        this.texts.set(owner, this.textsOf(owner).filter((t) => t.id !== d.message_id));
        break;
      case MAILBOX_EVENT.inviteSent:
        this.invites.set(owner, [...this.invitesOf(owner), { id: ev.position, from: String(d.from), to: owner, session_id: String(d.session_id), sent_at: secondsOf(ev.at), answer: null }]);
        break;
      case MAILBOX_EVENT.inviteAnswered: {
        const inv = this.invitesOf(owner).find((i) => i.id === d.invite_id);
        if (!inv) break;
        inv.answer = d.answer as InviteAnswer;
        if (inv.answer === "block") this.blocked.set(owner, new Set([...(this.blocked.get(owner) ?? []), inv.from]));
        break;
      }
    }
  }

  /** A client's signed mailbox event checked (live-server/src/mailbox.rs:34-135):
   *  null to append it, else the refusal. */
  check(a: Account, b: { stream: string; type: string; data: unknown }): Reply | null {
    const d = (b.data ?? {}) as Record<string, unknown>;
    const me = a.xuid;
    const owner = ownerOf(b.stream);
    if (!owner || !this.world.accounts.has(owner)) return fail(404, "not_found", "no such mailbox");
    switch (b.type) {
      case MAILBOX_EVENT.textSent: {
        if (d.from !== me) return fail(400, "invalid", "from must be you");
        if (owner === me) return fail(400, "invalid", "that's you");
        const bad = textError(typeof d.text === "string" ? d.text : "");
        if (bad) return fail(400, "invalid", bad);
        if (!this.social.friendsOf(me).friends.some((f) => f.xuid === owner)) return fail(403, "forbidden", "you can only message friends");
        return this.textsOf(owner).length >= TEXT_BOX_MAX ? fail(409, "conflict", "that mailbox is full") : null;
      }
      case MAILBOX_EVENT.textDeleted:
        if (owner !== me || d.by !== me) return fail(403, "forbidden", "only the owner deletes");
        return this.textsOf(me).some((t) => t.id === d.message_id) ? null : fail(404, "not_found", "no such message");
      case MAILBOX_EVENT.inviteSent: {
        if (d.from !== me) return fail(400, "invalid", "from must be you");
        const s = this.sessions.all.get(String(d.session_id));
        if (!s || s.state !== "open" || s.host_xuid !== me) return fail(403, "forbidden", "invite to an open session you host");
        if (this.blocked.get(owner)?.has(me)) return fail(403, "forbidden", "they don't take your invitations");
        const pending = this.invitesOf(owner).filter((i) => i.answer === null);
        if (pending.some((i) => i.from === me && i.session_id === d.session_id)) return fail(409, "conflict", "already invited");
        return pending.length >= INVITE_BOX_MAX ? fail(409, "conflict", "that mailbox is full") : null;
      }
      case MAILBOX_EVENT.inviteAnswered: {
        if (owner !== me || d.by !== me) return fail(403, "forbidden", "only the owner answers");
        const inv = this.invitesOf(me).find((i) => i.id === d.invite_id && i.session_id === d.session_id);
        if (!inv || inv.answer !== null) return fail(409, "conflict", "the invitation is gone");
        if (d.answer === "accept" && !this.open(inv.session_id)) return fail(409, "conflict", "that game has closed");
        return ["accept", "decline", "remove", "block"].includes(String(d.answer)) ? null : fail(400, "invalid", "unknown answer");
      }
      default: return fail(400, "invalid", "unknown mailbox event");
    }
  }

  /** The owner's read (live-server/src/mailbox.rs:193-238): pending invites
   *  to open sessions and the texts, each newest first, at most 100. */
  read(owner: string) {
    const newest = <T extends { id: number }>(xs: T[]) => [...xs].sort((a, b) => b.id - a.id).slice(0, 100);
    return {
      items: newest(this.invitesOf(owner).filter((i) => i.answer === null && this.open(i.session_id))).map((i) => ({ ...i, gamertag: this.tagOf(i.from) })),
      messages: newest(this.textsOf(owner)).map((t) => ({ ...t, gamertag: this.tagOf(t.from) })),
      next: null,
      position: this.world.log.length,
    };
  }

  handle(req: Request, u: URL): Reply | null {
    const m = u.pathname.match(/^\/v1\/accounts\/by-xuid\/([0-9a-fA-F]{16})\/mailbox$/);
    if (!m || req.method !== "GET") return null;
    const owner = m[1]!.toLowerCase();
    if (!this.world.accounts.has(owner)) return fail(404, "not_found", "no such account");
    // The owner only (mock: the bearer's issuer, parsed, not verified).
    const auth = req.headers.get("authorization");
    const iss = auth?.startsWith("Bearer ") ? (parseJws(auth.slice(7).trim())?.payload as { iss?: string } | undefined)?.iss : undefined;
    if (!iss || authorXuid(iss) !== owner) return fail(403, "forbidden", "only the owner reads a mailbox");
    return json(this.read(owner));
  }

  /** An event by a seeded account, signed by its own key, folded in. */
  private bySeeded(a: Account, type: string, to: string, data: Record<string, unknown>) {
    this.fold(this.world.append(mailboxStream(to), [{ type, data }], a)[0]!);
  }

  /** A text from seeded `from` to `to` (no friendship asked: sample data). */
  sendSample(from: Account, to: string, text: string) {
    this.bySeeded(from, MAILBOX_EVENT.textSent, to, { from: from.xuid, text });
  }

  /** An invitation to `to` from the seeded host of an open session, if any. */
  inviteSample(to: string): boolean {
    for (const s of this.sessions.all.values()) {
      const host = this.world.accounts.get(s.host_xuid);
      if (s.state !== "open" || !host || host.external || host.xuid === to) continue;
      this.bySeeded(host, MAILBOX_EVENT.inviteSent, to, { from: host.xuid, session_id: s.session_id });
      return true;
    }
    return false;
  }

  /** A web sign-up's mailbox: two texts, then a game invitation. */
  welcome(xuid: string, wait: (f: () => void, ms: number) => void = (f, ms) => { setTimeout(f, ms); }) {
    const a = this.world.accounts.get(xuid);
    if (!a?.external) return;
    WELCOME_TEXTS.forEach(([tag, text], i) => wait(() => {
      const from = this.world.accountByTag(tag);
      if (from && !from.external) this.sendSample(from, xuid, text);
    }, 3000 + i * 1500));
    wait(() => { this.inviteSample(xuid); }, 6000);
  }
}
