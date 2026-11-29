// The site's one screen (docs/runtime/web-play.md): our menu over
// Amsterdam's real buildings (./city.ts). Before a disc it opens one, by
// picker or by drop; after, it offers Play (once the browser build can run
// the game), the tag browser and another disc. The disc report opens over
// it, so the city keeps drifting underneath.

import { For, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import type { City } from "./city";
import { MenuMusic } from "./MenuMusic";
import { listNav } from "./nav";
import { open, type Opened, type Progress } from "./disc";
import { canBoot, check } from "./report";
import { Loading } from "./Loading";
import { Report } from "./DiscReport";
import { canRemember, forget, last, lastScore, forgetScore, keepScore, type MenuScore, pickFolder, pickIso, reopen, type Remembered } from "./remember";

type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

const ATTRIBUTION = "Buildings © Kadaster (CC BY 4.0) · Aerial imagery via PDOK";

export function Home() {
  let canvas!: HTMLCanvasElement;
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  const [city, setCity] = createSignal<City>();
  const [cityReady, setCityReady] = createSignal(false);
  const [place, setPlace] = createSignal("");
  const [cityErr, setCityErr] = createSignal(false);
  const [started, setStarted] = createSignal(false);
  const [opened, setOpened] = createSignal<Opened | null>(null);
  const [report, setReport] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<Progress | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);
  const [kept, setKept] = createSignal<Remembered | null>(null);

  const [score, setScore] = createSignal<MenuScore | null>(null);
  function rememberScore(value: MenuScore) {
    setScore(value);
    void keepScore(value);
  }
  function forgetMusic() {
    setScore(null);
    void forgetScore();
    nav.setSel(0);
  }
  let gone = false;
  onMount(() => {
    void last().then(setKept);
    void lastScore().then(value => { if (!gone && !score()) setScore(value); });
    import("./city")
      .then(({ startCity }) => {
        if (!gone) setCity(startCity(canvas, { ready: () => setCityReady(true), place: setPlace }));
      })
      .catch(() => setCityErr(true));
  });
  onCleanup(() => { gone = true; city()?.stop(); });
  createEffect(() => city()?.menu(started()));
  createEffect(() => city()?.cover(report() || busy() !== null));

  async function take(files: File[], what: string) {
    if (!files.length || busy()) return;
    setStarted(true);
    setErr(null);
    setBusy(what);
    setProg(null);
    try {
      setOpened(await open(files, setProg));
      nav.setSel(items().findIndex((it) => !it.disabled));
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(null);
      setProg(null);
    }
  }

  /** A browser picker that also remembers the choice, or the plain input. */
  async function choose(pickRemembered: () => Promise<File[]>, input: HTMLInputElement, what: string) {
    if (!canRemember()) { input.click(); return; }
    try {
      const files = await pickRemembered();
      void last().then(setKept);
      await take(files, what);
    } catch (e) {
      if ((e as Error).name !== "AbortError") setErr((e as Error).message);
    }
  }

  async function resume(r: Remembered) {
    try {
      await take(await reopen(r), `Reading ${r.name}`);
    } catch (e) {
      setErr((e as Error).message);
    }
  }

  const before = (): Item[] => {
    const r = kept();
    const open: Item[] = [
      { label: "Open disc image", hint: "An .iso or .xiso of your own disc", go: () => void choose(pickIso, isoInput, "Reading the disc image") },
      { label: "Open game folder", hint: "A folder with default.xbe and the maps folder", go: () => void choose(pickFolder, dirInput, "Reading the game folder") },
    ];
    const editor: Item = { label: "Editor", hint: "Edit your own maps' tags, in the browser", go: () => { location.href = "/editor/"; } };
    if (!r) {
      const items = [...open, editor];
      if (score()) items.push({ label: "Forget menu music", hint: "Remove this browser’s saved soundtrack", go: forgetMusic });
      return items;
    }
    return [
      { label: "Continue", hint: `Your last ${r.kind === "iso" ? "disc image" : "game folder"}: ${r.name}`, go: () => void resume(r) },
      ...open,
      editor,
      { label: "Forget this disc", hint: `Stop remembering ${r.name} in this browser`, go: () => { void forget(); setKept(null); forgetMusic(); } },
    ];
  };
  const items = (): Item[] => {
    if (!started()) return [{ label: "Press start to continue", hint: "Enter, Space or A", go: () => setStarted(true) }];
    const o = opened();
    if (!o) return before();
    return [
      { label: "Play", hint: canBoot(o.report) ? "Load the game from your disc" : "This disc can't boot yet (see below)", disabled: !canBoot(o.report), go: () => setLoading(true) },
      { label: "Browse tags", hint: `${o.report.maps.length} maps on this disc`, go: () => setReport(true) },
      { label: "Open another disc", hint: "Pick a different image or folder", go: () => { setOpened(null); setLoading(false); nav.setSel(0); } },
    ];
  };
  const nav = listNav({
    items,
    pick: (i) => items()[i]?.go(),
    back: () => { if (opened()) setOpened(null); else setStarted(false); nav.setSel(0); },
    startSelects: () => !started(),
    paused: () => busy() !== null || report() || (loading() && !!opened()),
  });

  const pct = () => {
    const p = prog();
    if (!p || p.step !== "maps" || p.total === 0) return 100;
    return Math.round((p.done / p.total) * 100);
  };
  const stepText = () => {
    const p = prog();
    if (!p) return "Starting";
    if (p.step === "starting") return p.current ? `Opening ${p.current}` : "Opening";
    if (p.step === "executable") return "Reading the executable";
    if (p.done >= p.total) return "Done";
    return `Map ${p.done + 1} of ${p.total} · ${p.current}`;
  };

  const sub = () => {
    const x = opened()?.report.xbe;
    if (x) return `${x.title_name} · ${x.title_id}`;
    return "Game files";
  };

  let dragDepth = 0;
  return (
    <main
      class="land"
      classList={{ dragging: drag(), "land-title": !started() }}
      onDragEnter={(e) => {
        if (e.dataTransfer?.types.includes("Files")) { dragDepth++; setDrag(true); }
      }}
      onDragOver={(e) => e.preventDefault()}
      onDragLeave={() => { if (dragDepth > 0 && --dragDepth === 0) setDrag(false); }}
      onDrop={(e) => {
        e.preventDefault();
        dragDepth = 0;
        setDrag(false);
        void take([...(e.dataTransfer?.files ?? [])], "Reading what you dropped");
      }}
    >
      <canvas ref={canvas} class="land-city" classList={{ ready: cityReady() }} aria-hidden="true" />
      <div class="land-shade" aria-hidden="true" />
      <div class="land-signal" aria-hidden="true"><i /><i /><i /><i /><i /></div>
      <Show when={!report() && !(loading() && opened())}>
        <nav class="land-menu" aria-label="Main menu">
          <header class="land-head">
            <h1 class="land-mark">h2r</h1>
            <Show when={opened()}><span class="land-disc">{sub()}</span></Show>
          </header>
          <Show when={busy()}>
            <div class="load" role="status" aria-live="polite">
              <p class="load-what">{busy()}</p>
              <div class="load-bar"><i style={{ width: `${pct()}%` }} classList={{ sweep: !prog() || prog()!.step !== "maps" }} /></div>
              <p class="load-file">{stepText()}</p>
            </div>
          </Show>
          <ul class="land-options" aria-label="Choose an action" aria-busy={!!busy()} hidden={!!busy()}>
            <For each={items()}>
              {(it, i) => (
                <li>
                  <button
                    type="button"
                    disabled={it.disabled || !!busy()}
                    aria-describedby={nav.sel() === i() ? "land-hint" : undefined}
                    classList={{ on: nav.sel() === i(), off: !!it.disabled }}
                    onMouseEnter={() => !it.disabled && nav.setSel(i())}
                    onFocus={() => nav.setSel(i())}
                    onClick={() => !busy() && !it.disabled && it.go()}
                  >
                    {it.label}
                  </button>
                </li>
              )}
            </For>
          </ul>
          <p id="land-hint" class="land-hint">{busy() ? "" : items()[nav.sel()]?.hint}</p>
          <Show when={err()}><p class="land-err" role="alert">{err()}</p></Show>
          <Show when={opened() && !busy()}>
            <ul class="checks">
              <For each={check(opened()!.report)}>{(c) => <li classList={{ bad: !c.ok }}>{c.ok ? "✓" : "!"} {c.text}</li>}</For>
            </ul>
          </Show>

        </nav>
        <Show when={started()}><div class="land-controls">
          <span><kbd>↑</kbd><kbd>↓</kbd> Move</span>
          <span><kbd>Enter</kbd> / <kbd>A</kbd> Select</span>
          <Show when={opened()}><span><kbd>Esc</kbd> / <kbd>B</kbd> Back</span></Show>
          <Show when={!opened()}><span>Drop a disc image anywhere</span></Show>
        </div></Show>
      </Show>
      <Show when={report() && opened()}>
        {(o) => <div class="land-report"><Report opened={o()} onBack={() => setReport(false)} /></div>}
      </Show>
      <Show when={loading() && opened()}>
        {(o) => <div class="land-report"><Loading opened={o()} onBack={() => setLoading(false)} /></div>}
      </Show>
      <footer class="land-foot">
        <Show when={!report() && !(loading() && opened())}>
          <span class="land-location">{place() ? `${place()}, Amsterdam` : "Amsterdam"}</span>
        </Show>
        <MenuMusic disc={opened()} score={score()} started={started()} remember={rememberScore} busy={busy() !== null} open={files => void take(files, "Reading the menu music")} />
        <a
          class="land-credit"
          href="https://www.pdok.nl/introductie/-/article/3d-basisvoorziening-1"
          onKeyDown={(e) => { if (e.key === "Enter") e.stopPropagation(); }}
        >
          {ATTRIBUTION}
        </a>
        <Show when={cityErr()}><span role="status">3D backdrop unavailable</span></Show>
      </footer>
      <input ref={isoInput} type="file" accept=".iso,.xiso" hidden onChange={(e) => void take([...(e.currentTarget.files ?? [])], "Reading the disc image")} />
      <input
        ref={(el) => { dirInput = el; el.setAttribute("webkitdirectory", ""); }}
        type="file"
        multiple
        hidden
        onChange={(e) => void take([...(e.currentTarget.files ?? [])], "Reading the game folder")}
      />
    </main>
  );
}
