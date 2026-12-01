import { afterEach, describe, expect, test } from "bun:test";
import {
  INVITE_BOX_MAX, TEXT_BOX_MAX, TEXT_MAX, clip, mailboxApi, mailboxErrorText, mailboxStream, mailboxWrites, normalizeMailbox, textError,
} from "../src/api/mailbox";
import { emptyMailbox, foldMailbox, mailboxCounts, withItems, type MailboxEvent } from "../src/state/mailbox-model";
import { eventBody, postEvent, signEvent, TYP_EVENT, WriteError } from "../src/state/sign";
import type { LocalAccount } from "../src/state/account";
import { canonicalJson, parseJws } from "../src/state/verify";

const A = "0009000000000001", B = "0009000000000002", C = "0009000000000003";
const TAGS: Record<string, string> = { [A]: "Alpha", [B]: "Bravo", [C]: "Charlie" };
const tagOf = (x: string) => TAGS[x] ?? x;
const at = (s: number) => new Date(Date.UTC(2026, 10, 15, 20, 0, s)).toISOString();
const sec = (s: number) => Date.UTC(2026, 10, 15, 20, 0, s) / 1000;

const text = (pos: number, from: string, body: string, s = pos, stream = mailboxStream(A)): MailboxEvent =>
  ({ position: pos, stream, type: "MessageSent", at: at(s), data: { from, text: body } });
const invite = (pos: number, from: string, session: string, s = pos): MailboxEvent =>
  ({ position: pos, stream: mailboxStream(A), type: "GameInviteSent", at: at(s), data: { from, session_id: session } });
const answered = (pos: number, inviteId: number, session: string, answer = "decline"): MailboxEvent =>
  ({ position: pos, stream: mailboxStream(A), type: "GameInviteAnswered", at: at(pos), data: { by: A, session_id: session, invite_id: inviteId, answer } });
const deleted = (pos: number, id: number): MailboxEvent =>
  ({ position: pos, stream: mailboxStream(A), type: "MessageDeleted", at: at(pos), data: { by: A, message_id: id } });

const fold = (evs: MailboxEvent[]) => evs.reduce((s, e) => foldMailbox(s, e, tagOf), emptyMailbox(A));

describe("the mailbox document", () => {
  test("maps invitations and texts into one list, newest first, dropping junk", () => {
    const items = normalizeMailbox({
      items: [
        { id: 5, from: B.toUpperCase(), to: A, gamertag: "Bravo", session_id: "8000000000000001", sent_at: 100, answer: null },
        { id: 2, from: C, gamertag: "Charlie", session_id: "s2", sent_at: 50, answer: null },
        { id: 3, from: C, session_id: "s3", answer: "decline" },
        { from: C },
        "junk",
      ],
      messages: [
        { id: 4, from: B, to: A, gamertag: "Bravo", text: "hi", sent_at: 90 },
        { id: 9, from: C, text: 7 },
      ],
      next: null, position: 12,
    });
    expect(items.map((i) => [i.kind, i.id])).toEqual([["invite", 5], ["text", 4], ["invite", 2]]);
    expect(items[0]).toEqual({ kind: "invite", id: 5, from: B, gamertag: "Bravo", sessionId: "8000000000000001", sentAt: 100 });
    expect(items[1]).toEqual({ kind: "text", id: 4, from: B, gamertag: "Bravo", text: "hi", sentAt: 90 });
    expect(normalizeMailbox(null)).toEqual([]);
    expect(normalizeMailbox({ messages: [{ id: 1, from: B, text: "old server" }] }).length).toBe(1);
  });
});

describe("mailbox events fold into the owner's list", () => {
  test("a text and an invitation arrive, newest first", () => {
    const s = fold([text(3, B, "hello"), invite(5, C, "s1"), text(4, C, "yo")]);
    expect(s.items.map((i) => [i.kind, i.id])).toEqual([["invite", 5], ["text", 4], ["text", 3]]);
    expect(s.items[2]).toEqual({ kind: "text", id: 3, from: B, gamertag: "Bravo", text: "hello", sentAt: sec(3) });
    expect(s.items[0]).toEqual({ kind: "invite", id: 5, from: C, gamertag: "Charlie", sessionId: "s1", sentAt: sec(5) });
  });

  test("order follows the log position, not delivery order", () => {
    expect(fold([text(9, B, "late"), text(2, B, "early")]).items.map((i) => i.id)).toEqual([9, 2]);
  });

  test("re-delivery adds nothing and returns the same state", () => {
    const once = fold([text(3, B, "hello"), invite(5, C, "s1")]);
    expect(foldMailbox(once, text(3, B, "hello"), tagOf)).toBe(once);
    expect(foldMailbox(once, invite(5, C, "s1"), tagOf)).toBe(once);
    expect(fold([text(3, B, "hello"), text(3, B, "hello"), invite(5, C, "s1"), invite(5, C, "s1")]).items.length).toBe(2);
  });

  test("an answered invitation leaves, whatever the answer; a second answer changes nothing", () => {
    for (const a of ["accept", "decline", "remove", "block"]) {
      const s = fold([invite(5, B, "s1"), text(6, B, "hi"), answered(7, 5, "s1", a)]);
      expect(s.items.map((i) => i.id)).toEqual([6]);
      expect(foldMailbox(s, answered(7, 5, "s1", a), tagOf)).toBe(s);
    }
  });

  test("an answer never removes a text with the same id, nor a delete an invitation", () => {
    const s = fold([invite(5, B, "s1"), text(6, B, "hi")]);
    expect(foldMailbox(s, answered(8, 6, "s1"), tagOf)).toBe(s);
    expect(foldMailbox(s, deleted(8, 5), tagOf)).toBe(s);
  });

  test("a deleted text leaves; deleting an unknown one changes nothing", () => {
    const s = fold([text(3, B, "a"), text(4, B, "b"), deleted(5, 3)]);
    expect(s.items.map((i) => i.id)).toEqual([4]);
    expect(foldMailbox(s, deleted(6, 3), tagOf)).toBe(s);
    expect(foldMailbox(s, deleted(6, 99), tagOf)).toBe(s);
  });

  test("events on another stream, other kinds and malformed data are ignored", () => {
    const s = fold([text(3, B, "a")]);
    expect(foldMailbox(s, text(4, A, "my own send", 4, mailboxStream(B)), tagOf)).toBe(s);
    expect(foldMailbox(s, { position: 5, stream: mailboxStream(A), type: "FriendRequested", at: at(5), data: {} }, tagOf)).toBe(s);
    expect(foldMailbox(s, { position: 6, stream: mailboxStream(A), type: "MessageSent", at: at(6), data: { from: B } }, tagOf)).toBe(s);
    expect(foldMailbox(s, { position: 7, stream: mailboxStream(A), type: "GameInviteSent", at: at(7), data: null }, tagOf)).toBe(s);
  });

  test("the fold does not mutate the state it was given", () => {
    const s0 = fold([text(3, B, "a")]);
    const frozen = JSON.stringify(s0);
    foldMailbox(s0, text(4, B, "b"), tagOf);
    foldMailbox(s0, deleted(5, 3), tagOf);
    expect(JSON.stringify(s0)).toBe(frozen);
  });

  test("a re-read replaces the list, newest first", () => {
    const s = withItems(fold([text(3, B, "a")]), normalizeMailbox({ messages: [{ id: 1, from: B, text: "x" }, { id: 8, from: C, text: "y" }] }));
    expect(s.items.map((i) => i.id)).toEqual([8, 1]);
    expect(s.owner).toBe(A);
  });
});

describe("counts", () => {
  test("invitations are pending game invites only; messages are texts", () => {
    expect(mailboxCounts([])).toEqual({ invitations: 0, messages: 0 });
    const s = fold([text(1, B, "a"), text(2, B, "b"), invite(3, C, "s1"), invite(4, B, "s2"), text(5, C, "c")]);
    expect(mailboxCounts(s.items)).toEqual({ invitations: 2, messages: 3 });
    const after = fold([text(1, B, "a"), invite(3, C, "s1"), answered(6, 3, "s1"), deleted(7, 1)]);
    expect(mailboxCounts(after.items)).toEqual({ invitations: 0, messages: 0 });
  });
});

describe("text limits and clipping", () => {
  test("mirrors the server's limits", () => {
    expect(TEXT_MAX).toBe(512);
    expect(TEXT_BOX_MAX).toBe(100);
    expect(INVITE_BOX_MAX).toBe(100);
    expect(textError("hello")).toBeNull();
    expect(textError("a\nb\tc")).toBeNull();
    expect(textError("x".repeat(512))).toBeNull();
    expect(textError("x".repeat(513))).toMatch(/512/);
    expect(textError("")).not.toBeNull();
    expect(textError("  \n ")).not.toBeNull();
    expect(textError("bell\u0007")).toMatch(/control/);
    // 512 astral characters are 1024 UTF-16 units but 512 characters.
    expect(textError("😀".repeat(512))).toBeNull();
    expect(textError("😀".repeat(513))).not.toBeNull();
  });

  test("clip cuts with an ellipsis and leaves what fits whole", () => {
    expect(clip("hello", 5)).toBe("hello");
    expect(clip("hello world", 8)).toBe("hello w…");
    expect(clip("hello world", 6)).toBe("hello…");
    expect(clip("😀😀😀😀", 3)).toBe("😀😀…");
    expect(clip("abc", 0)).toBe("…");
    expect(clip("", 4)).toBe("");
  });
});

describe("request builders", () => {
  test("a text goes on the recipient's stream, from the sender", () => {
    expect(mailboxWrites.text(A, B, "hi")).toEqual({ stream: `mailbox-${B}`, type: "MessageSent", data: { from: A, text: "hi" } });
  });
  test("deleting and answering go on the owner's own stream", () => {
    expect(mailboxWrites.deleteText(A, 42)).toEqual({ stream: `mailbox-${A}`, type: "MessageDeleted", data: { by: A, message_id: 42 } });
    expect(mailboxWrites.answerInvite(A, 7, "8000000000000001", "accept")).toEqual({
      stream: `mailbox-${A}`, type: "GameInviteAnswered", data: { by: A, session_id: "8000000000000001", invite_id: 7, answer: "accept" },
    });
  });
  test("refusals in words", () => {
    expect(mailboxErrorText(403, "x")).toMatch(/friends/);
    expect(mailboxErrorText(409, "x")).toMatch(/full|pending/);
    expect(mailboxErrorText(500, "boom")).toBe("boom");
  });
});

describe("reading and signing", () => {
  const realFetch = globalThis.fetch;
  afterEach(() => { globalThis.fetch = realFetch; });
  const target = { base: "http://localhost", api: "http://localhost/v1" };

  test("reads the owner's mailbox with a read token", async () => {
    let seen: { url: string; init: RequestInit } | null = null;
    globalThis.fetch = (async (url: string, init: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ items: [], messages: [{ id: 4, from: B, gamertag: "Bravo", text: "hi", sent_at: 9 }], next: null, position: 5 }));
    }) as unknown as typeof fetch;
    const items = await mailboxApi(target, async () => "tok").read(A);
    const s = seen as unknown as { url: string; init: RequestInit };
    expect(s.url).toBe(`http://localhost/v1/accounts/by-xuid/${A}/mailbox`);
    expect((s.init.headers as Record<string, string>).authorization).toBe("Bearer tok");
    expect(items.map((i) => i.id)).toEqual([4]);
  });

  test("a refused read throws with the server's status and code", async () => {
    globalThis.fetch = (async () => new Response(JSON.stringify({ error: "forbidden", message: "only the mailbox owner reads it" }), { status: 403 })) as unknown as typeof fetch;
    const e = await mailboxApi(target, async () => null).read(A).catch((x) => x);
    expect(e.status).toBe(403);
    expect(e.code).toBe("forbidden");
  });

  const me: LocalAccount = {
    xuid: A, gamertag: "Alpha", id: `acct:${A}@localhost`, server: "http://localhost", server_id: "localhost",
    kid: "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k",
    key: "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A", x: "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo",
  };

  test("a text is posted as a signed h2live-event on the recipient's mailbox stream", async () => {
    let seen: { url: string; init: RequestInit } | null = null;
    const fetchFn = (async (url: string, init: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ position: 77 }), { status: 201 });
    }) as unknown as typeof fetch;
    const pos = await postEvent("http://localhost/v1", "localhost", me, mailboxWrites.text(A, B, "hi"), fetchFn, Date.now());
    expect(pos).toBe(77);
    const s = seen as unknown as { url: string; init: RequestInit };
    expect(s.url).toBe("http://localhost/v1/events");
    expect((s.init.headers as Record<string, string>)["content-type"]).toBe("application/jose");
    const p = parseJws(String(s.init.body))!;
    expect(p.header as unknown).toEqual({ alg: "EdDSA", kid: me.kid, typ: TYP_EVENT });
    expect(p.payload).toMatchObject({ stream: `mailbox-${B}`, type: "MessageSent", author: me.id, data: { from: A, text: "hi" } });
  });

  test("the signed body is canonical JSON of the event", async () => {
    const body = eventBody(me, mailboxWrites.deleteText(A, 3), Date.UTC(2026, 10, 15, 20, 0, 0), "n0nce");
    const jws = await signEvent(me, body);
    expect(canonicalJson(body)).toContain("\"type\":\"MessageDeleted\"");
    expect(jws.split(".").length).toBe(3);
  });

  test("a refused write surfaces as a WriteError with the status", async () => {
    const fetchFn = (async () => new Response(JSON.stringify({ error: "forbidden", message: "only friends may message each other" }), { status: 403 })) as unknown as typeof fetch;
    const e = await postEvent("http://localhost/v1", "localhost", me, mailboxWrites.text(A, C, "hi"), fetchFn).catch((x) => x);
    expect(e).toBeInstanceOf(WriteError);
    expect(e.status).toBe(403);
  });
});
