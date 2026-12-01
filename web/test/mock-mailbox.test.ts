// The mock's mailboxes (mock/mailbox.ts): the owner's read in the server's
// shape, the checks on the four mailbox events, and a sign-up's sample mail.
import { describe, expect, test } from "bun:test";
import { World, HOST } from "../mock/world";
import { Social } from "../mock/social";
import { Mailbox, WELCOME_TEXTS } from "../mock/mailbox";
import { b64urlEncode } from "../src/state/verify";
import { mailboxWrites, normalizeMailbox } from "../src/api/mailbox";

/** A token-shaped bearer for `xuid` (the mock parses, does not verify). */
function bearer(xuid: string): string {
  const part = (v: unknown) => b64urlEncode(new TextEncoder().encode(JSON.stringify(v)));
  return `Bearer ${part({ alg: "EdDSA" })}.${part({ iss: `acct:${xuid}@${HOST}`, lxm: "read" })}.sig`;
}

describe("the mock's mailboxes", () => {
  const w = new World();
  w.seed(10_000);
  const social = new Social(w);
  social.seed();
  const pete = w.accountByTag("Sneaky Pete")!;
  const mochi = w.accountByTag("Mochi")!;
  const lemon = w.accountByTag("Lemon Drop")!;
  const sessions = { all: new Map([["00000000000000aa", { session_id: "00000000000000aa", state: "open", host_xuid: pete.xuid }]]) };
  const box = new Mailbox(w, social, sessions);
  social.mail = box;
  const me = w.createExternalAccount("Walker", { kty: "OKP", crv: "Ed25519", x: "AAAA", kid: "k1" });

  const read = (owner: string, auth?: string) => {
    const u = new URL(`http://mock/v1/accounts/by-xuid/${owner}/mailbox`);
    return box.handle(new Request(u, { headers: auth ? { authorization: auth } : {} }), u)!;
  };

  test("a sign-up gets two texts and a game invitation, read as the web client reads them", () => {
    box.welcome(me.xuid, (f) => f());
    const r = read(me.xuid, bearer(me.xuid));
    expect(r.status).toBe(200);
    const items = normalizeMailbox(r.body);
    expect(items.filter((i) => i.kind === "text").map((i) => i.kind === "text" && i.text)).toEqual(WELCOME_TEXTS.map(([, t]) => t).reverse());
    const invite = items.find((i) => i.kind === "invite");
    expect(invite).toMatchObject({ from: pete.xuid, gamertag: "Sneaky Pete", sessionId: "00000000000000aa" });
  });

  test("only the owner reads; an unknown account is 404, not a 404 route", () => {
    expect(read(me.xuid).status).toBe(403);
    expect(read(me.xuid, bearer(pete.xuid)).status).toBe(403);
    expect(read("0009ffffffffffff", bearer("0009ffffffffffff")).status).toBe(404);
  });

  test("the events are checked as the server checks them", () => {
    const check = (a: typeof pete, e: { stream: string; type: string; data: unknown }) => box.check(a, e)?.status ?? 201;
    // Pete and Mochi are friends; Lemon Drop only asked.
    expect(check(pete, mailboxWrites.text(pete.xuid, mochi.xuid, "hello mochi"))).toBe(201);
    expect(check(lemon, mailboxWrites.text(lemon.xuid, pete.xuid, "hi"))).toBe(403);
    expect(check(pete, mailboxWrites.text(pete.xuid, mochi.xuid, "   "))).toBe(400);
    // Invitations: only to a session you host.
    expect(check(pete, mailboxWrites.invite(pete.xuid, mochi.xuid, "00000000000000aa"))).toBe(201);
    expect(check(mochi, mailboxWrites.invite(mochi.xuid, pete.xuid, "00000000000000aa"))).toBe(403);
    // The owner deletes and answers; others can't.
    const items = normalizeMailbox(read(me.xuid, bearer(me.xuid)).body);
    const text = items.find((i) => i.kind === "text")!, invite = items.find((i) => i.kind === "invite")!;
    expect(check(me, mailboxWrites.deleteText(me.xuid, text.id))).toBe(201);
    expect(check(pete, mailboxWrites.deleteText(me.xuid, text.id))).toBe(403);
    expect(check(me, mailboxWrites.answerInvite(me.xuid, invite.id, "00000000000000aa", "decline"))).toBe(201);
    expect(check(me, mailboxWrites.answerInvite(me.xuid, invite.id, "ffffffffffffffff", "decline"))).toBe(409);
  });

  test("a declined invitation leaves the read; a deleted text too", () => {
    const items = normalizeMailbox(read(me.xuid, bearer(me.xuid)).body);
    const text = items.find((i) => i.kind === "text")!, invite = items.find((i) => i.kind === "invite")!;
    const ev = (e: { stream: string; type: string; data: unknown }) => box.fold(w.append(e.stream, [{ type: e.type, data: e.data }], null)[0]!);
    ev(mailboxWrites.deleteText(me.xuid, text.id));
    ev(mailboxWrites.answerInvite(me.xuid, invite.id, "00000000000000aa", "decline"));
    const after = normalizeMailbox(read(me.xuid, bearer(me.xuid)).body);
    expect(after.map((i) => i.id)).not.toContain(text.id);
    expect(after.some((i) => i.kind === "invite")).toBe(false);
  });
});
