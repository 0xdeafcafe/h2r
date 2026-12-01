// The sign-in code's state and the recover form (src/state/recovery.ts is
// the API, which calls the sign-in code "recovery"):
//   - `createRecovery`: the signed-in account's sign-in code, hidden until
//     asked for and then counting down, its authenticator setup, and making
//     a new one; the code level's SIGN-IN CODE shows it (Dashboard.tsx
//     `openCodePanel`, docs/live/web/xdash/code.md). Right after sign-up its
//     first look shows the setup and the code;
//   - /dash/recover: a new device signs in with its gamertag and a code.

import { Show, createEffect, createMemo, createSignal, on, onCleanup, type Accessor } from "solid-js";
import { identity } from "../state/identity";
import { live } from "../state/live";
import { now } from "../lib/now";
import { fetchWellKnown } from "../api/server";
import {
  codeError, fetchRecovery, MASKED_CODE, normalizeCode, recoverAccount, RecoverError, REVEAL_MS, secondsLeft, setupRecovery,
  shownCode, type Recovery,
} from "../state/recovery";
import { gamertagError, type LocalAccount } from "../state/account";
import { adminState } from "../admin/state";
import { copyText } from "./Server";
import { Plate } from "./parts";

/** The sign-in code setup a sign-up just got, shown once on the next screen. */
const [fresh, setFresh] = createSignal<{ xuid: string; rec: Recovery } | null>(null);
export const keepFreshRecovery = (xuid: string, rec: Recovery) => setFresh({ xuid, rec });
/** Whether `xuid`'s fresh setup is still to be shown. */
export const hasFreshRecovery = (xuid: string) => fresh()?.xuid === xuid;

export interface RecoveryState {
  rec: Accessor<Recovery | null>;
  phase: Accessor<"loading" | "none" | "ready" | "error">;
  error: Accessor<string | null>;
  /** Just signed up: this is the first look at it. */
  isNew: Accessor<boolean>;
  showSetup: Accessor<boolean>;
  toggleSetup(): void;
  /** The code in view (it hides itself after REVEAL_MS, and on leaving). */
  revealed: Accessor<boolean>;
  toggleReveal(): void;
  /** The code as shown: itself or masked. */
  shown: Accessor<string>;
  /** Seconds until the code rolls over. */
  left: Accessor<number>;
  busy: Accessor<boolean>;
  /** Set up or replace the code now (asked already, or none to replace),
   *  the setup then showing; false with `error` set when the server refused. */
  renew(): Promise<boolean>;
  copyCode(): Promise<boolean>;
}

/** The signed-in account's recovery, read when the screen opens and again
 *  each time the code rolls over. */
export function createRecovery(active: Accessor<boolean>): RecoveryState {
  const [rec, setRec] = createSignal<Recovery | null>(null);
  const [phase, setPhase] = createSignal<"loading" | "none" | "ready" | "error">("loading");
  const [error, setError] = createSignal<string | null>(null);
  const [isNew, setIsNew] = createSignal(false);
  const [showSetup, setShowSetup] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [revealUntil, setRevealUntil] = createSignal(0);
  const revealed = () => now() < revealUntil();
  const hide = () => setRevealUntil(0);
  // A hidden tab hides the code too.
  const onVisibility = () => { if (document.visibilityState === "hidden") hide(); };
  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", onVisibility);
    onCleanup(() => document.removeEventListener("visibilitychange", onVisibility));
  }
  let seq = 0, fetching = false, lastFetch = 0;

  const ctx = () => {
    const me = identity.me(), wk = live.wellKnown();
    return me && wk ? { me, aud: wk.id, api: live.server().api } : null;
  };

  async function load(quiet: boolean) {
    const c = ctx();
    if (!c) return;
    const n = ++seq;
    fetching = true;
    lastFetch = Date.now();
    if (!quiet) setPhase("loading");
    try {
      const r = await fetchRecovery(c.api, c.aud, c.me);
      if (n !== seq) return;
      setRec(r);
      setPhase(r ? "ready" : "none");
      setError(null);
    } catch (x) {
      if (n !== seq) return;
      setError(`couldn't read your sign-in code: ${(x as Error).message}`);
      if (!quiet || !rec()) setPhase("error");
    } finally { fetching = false; }
  }

  createEffect(on(() => [active(), identity.me()?.xuid, live.wellKnown()?.id], () => {
    // Leaving the screen (or switching account) hides the code.
    hide();
    if (!active()) return;
    const me = identity.me(), f = fresh();
    if (me && f && f.xuid === me.xuid) {
      setFresh(null);
      // Just made: the code is to be written down, so it shows.
      setRec(f.rec); setPhase("ready"); setIsNew(true); setShowSetup(true); setRevealUntil(Date.now() + REVEAL_MS);
      return;
    }
    setIsNew(false); setShowSetup(false); setRec(null);
    void load(false);
  }));

  const left = createMemo(() => { const r = rec(); return r ? secondsLeft(r, now()) : 0; });
  // A new code each period; not more than one read every two seconds, so a
  // browser clock far off the server's can't spin.
  createEffect(() => {
    if (active() && phase() === "ready" && left() <= 0 && !fetching && now() - lastFetch > 2000) void load(true);
  });

  async function setup(): Promise<boolean> {
    const c = ctx();
    if (!c || busy()) return false;
    setBusy(true); setError(null);
    try {
      const r = await setupRecovery(c.api, c.aud, c.me);
      seq++;
      setRec(r); setPhase("ready"); setShowSetup(true);
      lastFetch = Date.now();
      return true;
    } catch (x) {
      setError(`couldn't set up a sign-in code: ${(x as Error).message}`);
      return false;
    } finally { setBusy(false); }
  }

  return {
    rec, phase, error, isNew, showSetup, left, busy, revealed,
    toggleSetup: () => setShowSetup(!showSetup()),
    toggleReveal: () => setRevealUntil(revealed() ? 0 : Date.now() + REVEAL_MS),
    shown: () => { const r = rec(); return r ? shownCode(r.code, revealUntil(), now()) : MASKED_CODE; },
    renew: setup,
    copyCode: async () => { const r = rec(); return r ? copyText(normalizeCode(r.code)) : false; },
  };
}

/** A new device takes an account over: gamertag and code. */
export function RecoverPlate(props: { onDone: (a: LocalAccount) => void }) {
  const [tag, setTag] = createSignal("");
  const [code, setCode] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [err, setErr] = createSignal<string | null>(null);
  async function submit(e: Event) {
    e.preventDefault();
    if (busy()) return;
    setErr(null);
    const t = tag().trim();
    const bad = gamertagError(t) ?? (codeError(code()) ? `code: ${codeError(code())}` : null);
    if (bad) { setErr(gamertagError(t) ? `gamertag: ${bad}` : bad); return; }
    setBusy(true);
    try {
      const wk = live.wellKnown() ?? (await fetchWellKnown(live.server().base));
      const a = await recoverAccount(live.server().api, live.server().base, wk.id, t, code());
      await identity.add(a);
      adminState.reset();
      props.onDone(a);
    } catch (x) {
      setErr(x instanceof RecoverError ? x.message : `couldn't sign in: ${(x as Error).message}`);
    } finally { setBusy(false); }
  }
  return (
    <Plate small="new device" title="sign in with a code" main>
      <p class="dx-signup-intro">Your gamertag and its sign-in code.</p>
      <form id="dash-recover" class="dx-form" onSubmit={submit}>
        <label for="dash-recover-tag">gamertag</label>
        <input id="dash-recover-tag" value={tag()} maxLength={15} onInput={(e) => setTag(e.currentTarget.value)} autocomplete="username" spellcheck={false} />
        <label for="dash-recover-code">code</label>
        <input id="dash-recover-code" value={code()} maxLength={9} inputmode="numeric" autocomplete="one-time-code" onInput={(e) => setCode(e.currentTarget.value)} placeholder="123-456" />
        <button type="submit" class="dx-go" disabled={busy()}>{busy() ? "signing in" : "sign in"}</button>
        <Show when={err()}><p class="dx-error" role="alert">{err()}</p></Show>
        <p class="dx-note">
          The sign-in code is on the account screen of a device that's still signed in, or in your authenticator app.
          This browser gets a new key for the account; to play, choose “download for h2” again afterwards.
        </p>
      </form>
    </Plate>
  );
}
