// The signed-in account's mailbox: texts and pending game invitations in one
// list, newest first. The stream socket is authenticated as the signed-in
// reader, and the server shows an account every event on its own
// `mailbox-<xuid>` stream (live-server/src/sessions.rs:681-714), so events
// fold in at once with foldMailbox (mailbox-model.ts) and a re-read follows
// shortly to stay exact. The server also drops an invitation silently when
// its session closes (live-server/src/mailbox.rs:209-215), so the list is
// read again when the tab is shown. Writes are signed events (state/sign.ts).
// The friends store (state/social.ts) is not touched.

import { createEffect, createRoot, createSignal, on } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { live } from "./live";
import { identity } from "./identity";
import { postEvent, WriteError } from "./sign";
import { emptyMailbox, foldMailbox, mailboxCounts, withItems, type MailboxState } from "./mailbox-model";
import { MAILBOX_EVENT_TYPES, mailboxApi, mailboxErrorText, mailboxWrites, textError, type InviteAnswer, type MailboxItem } from "../api/mailbox";
import type { EventWrite } from "../api/social";
import type { WireEvent, Xuid } from "../api/types";

export type MailboxWriteResult = { ok: true } | { ok: false; error: string };

function createMailbox() {
  const api = () => mailboxApi(live.server(), () => live.api().readToken());
  const tagOf = (x: Xuid) => live.state.accounts[x]?.gamertag ?? x;

  const [box, setBox] = createStore<{ owner: Xuid | null; items: MailboxItem[] }>({ owner: null, items: [] });
  const [loaded, setLoaded] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  let asked = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const later = (fn: () => void, ms = 500) => { clearTimeout(timer); timer = setTimeout(fn, ms); };

  const snapshot = (): MailboxState => ({ owner: box.owner ?? "", items: JSON.parse(JSON.stringify(box.items)) as MailboxItem[] });

  function load() {
    const me = identity.me();
    const srv = live.server().base;
    if (!me) { setBox({ owner: null, items: [] }); setLoaded(false); return; }
    void api().read(me.xuid).then((items) => {
      if (live.server().base !== srv || identity.me()?.xuid !== me.xuid) return;
      setBox("owner", me.xuid);
      setBox("items", reconcile(withItems(emptyMailbox(me.xuid), items).items));
      setLoaded(true);
      setError(null);
    }, (e) => { setLoaded(true); setError((e as Error).message); });
  }
  const ensure = () => { if (!asked) { asked = true; later(load, 0); } };

  // A sign-in, sign-out or server change starts over.
  createEffect(on(() => [identity.me()?.xuid ?? null, live.server().base], () => {
    setBox({ owner: null, items: [] });
    setLoaded(false);
    if (asked) later(load, 0);
  }, { defer: true }));

  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", () => { if (asked && document.visibilityState === "visible") load(); });
  }

  live.onEvent((ev: WireEvent) => {
    if (!asked || !MAILBOX_EVENT_TYPES.has(ev.type)) return;
    const me = identity.me();
    if (!me || box.owner !== me.xuid) return;
    const next = foldMailbox(snapshot(), ev, tagOf);
    setBox("items", reconcile(next.items));
    later(load);
  });

  const [busy, setBusy] = createSignal(false);
  async function write(w: EventWrite): Promise<MailboxWriteResult> {
    const me = identity.me();
    const wk = live.wellKnown();
    if (!me) return { ok: false, error: "sign in first" };
    if (!wk) return { ok: false, error: "this server didn't say who it is; try again in a moment" };
    setBusy(true);
    try {
      await postEvent(live.server().api, wk.id, me, w);
      later(load, 300); // the stream brings it back; re-read in case it lags
      return { ok: true };
    } catch (e) {
      if (e instanceof WriteError) return { ok: false, error: mailboxErrorText(e.status, e.message || e.code) };
      return { ok: false, error: (e as Error).message };
    } finally {
      setBusy(false);
    }
  }

  return {
    /** Newest first; empty until the first read. */
    items: (): MailboxItem[] => { ensure(); return box.items; },
    /** `{invitations: pending game invites, messages: texts}`. */
    counts: () => { ensure(); return mailboxCounts(box.items); },
    loaded: () => { ensure(); return loaded(); },
    error,
    refresh: load,
    /** A text to a friend (the server refuses a non-friend with 403). */
    sendText: async (to: Xuid, text: string): Promise<MailboxWriteResult> => {
      const me = identity.me()?.xuid;
      if (!me) return { ok: false, error: "sign in first" };
      const bad = textError(text);
      return bad ? { ok: false, error: bad } : write(mailboxWrites.text(me, to, text));
    },
    /** A game invitation to `to`, into the open session `sessionId` this
     *  account hosts (friendsModel.ts `hostedSession`). */
    sendInvite: async (to: Xuid, sessionId: string): Promise<MailboxWriteResult> => {
      const me = identity.me()?.xuid;
      return me ? write(mailboxWrites.invite(me, to, sessionId)) : { ok: false, error: "sign in first" };
    },
    deleteText: async (messageId: number): Promise<MailboxWriteResult> => {
      const me = identity.me()?.xuid;
      return me ? write(mailboxWrites.deleteText(me, messageId)) : { ok: false, error: "sign in first" };
    },
    answerInvite: async (inviteId: number, answer: InviteAnswer): Promise<MailboxWriteResult> => {
      const me = identity.me()?.xuid;
      if (!me) return { ok: false, error: "sign in first" };
      const inv = box.items.find((i) => i.kind === "invite" && i.id === inviteId);
      if (!inv || inv.kind !== "invite") return { ok: false, error: "that invitation is gone" };
      return write(mailboxWrites.answerInvite(me, inviteId, inv.sessionId, answer));
    },
    busy,
  };
}

export const mailbox = createRoot(createMailbox);
