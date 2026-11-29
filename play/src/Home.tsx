// The site's one screen (docs/runtime/web-play.md): our menu over
// Amsterdam's real buildings (./city.ts). Before a disc it opens one, by
// picker or by drop; after, it offers Play (once the browser build can run
// the game), the tag browser and another disc. The disc report opens over
// it, so the city keeps drifting underneath.

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { listNav } from "./nav";
import { open, type Opened, type Progress } from "./disc";
import { check } from "./report";
import { Report } from "./Report";
import { canRemember, forget, last, pickFolder, pickIso, reopen, type Remembered } from "./remember";

type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

const ATTRIBUTION = "Buildings: 3D Basisvoorziening, Kadaster / PDOK, CC BY 4.0";

export function Home() {
  let canvas!: HTMLCanvasElement;
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  const [cityErr, setCityErr] = createSignal(false);
  const [opened, setOpened] = createSignal<Opened | null>(null);
  const [report, setReport] = createSignal(false);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<Progress | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);
  const [kept, setKept] = createSignal<Remembered | null>(null);

  let stop: (() => void) | null = null;
  let gone = false;
  onMount(() => {
    void last().then(setKept);
    import("./city")
      .then((m) => { if (!gone) stop = m.startCity(canvas); })
      .catch(() => setCityErr(true));
  });
  onCleanup(() => { gone = true; stop?.(); });

  async function take(files: File[], what: string) {
    if (!files.length) return;
    setErr(null);
    setBusy(what);
    setProg(null);
    try {
      setOpened(await open(files, setProg));
      nav.setSel(0);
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
    if (!r) return [...open, editor];
    return [
      { label: "Continue", hint: `Your last ${r.kind === "iso" ? "disc image" : "game folder"}: ${r.name}`, go: () => void resume(r) },
      ...open,
      editor,
      { label: "Forget this disc", hint: `Stop remembering ${r.name} in this browser`, go: () => { void forget(); setKept(null); nav.setSel(0); } },
    ];
  };
  const items = (): Item[] => {
    const o = opened();
    if (!o) return before();
    return [
      { label: "Play", hint: "Starts the game once the browser build can run it", disabled: true, go: () => {} },
      { label: "Browse tags", hint: `${o.report.maps.length} maps on this disc`, go: () => setReport(true) },
      { label: "Open another disc", hint: "Pick a different image or folder", go: () => { setOpened(null); nav.setSel(0); } },
    ];
  };
  const nav = listNav({
    items,
    pick: (i) => items()[i]?.go(),
    back: () => { if (opened()) { setOpened(null); nav.setSel(0); } },
    paused: () => busy() !== null || report(),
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
    return opened() ? "game files" : "your disc, in your browser";
  };

  return (
    <main
      class="land"
      classList={{ dragging: drag() }}
      onDragOver={(e) => { e.preventDefault(); setDrag(true); }}
      onDragLeave={() => setDrag(false)}
      onDrop={(e) => { e.preventDefault(); setDrag(false); void take([...(e.dataTransfer?.files ?? [])], "Reading what you dropped"); }}
    >
      <canvas ref={canvas} class="land-city" aria-hidden="true" />
      <div class="land-shade" />
      <Show when={!report()}>
        <nav class="land-menu" aria-label="Main menu">
          <header class="land-head">
            <span class="land-mark">h2r</span>
            <span class="land-disc">{sub()}</span>
          </header>
          <Show when={busy()}>
            <div class="load" role="status" aria-live="polite">
              <p class="load-what">{busy()}</p>
              <div class="load-bar"><i style={{ width: `${pct()}%` }} classList={{ sweep: !prog() || prog()!.step !== "maps" }} /></div>
              <p class="load-file">{stepText()}</p>
            </div>
          </Show>
          <ul role="listbox" classList={{ dim: !!busy() }}>
            <For each={items()}>
              {(it, i) => (
                <li
                  role="option"
                  aria-selected={nav.sel() === i()}
                  aria-disabled={it.disabled}
                  classList={{ on: nav.sel() === i(), off: !!it.disabled }}
                  onMouseEnter={() => !it.disabled && nav.setSel(i())}
                  onClick={() => !it.disabled && it.go()}
                >
                  {it.label}
                </li>
              )}
            </For>
          </ul>
          <p class="land-hint">{busy() ? "" : items()[nav.sel()]?.hint}</p>
          <Show when={err()}><p class="land-err" role="alert">{err()}</p></Show>
          <Show when={opened() && !busy()}>
            <ul class="checks">
              <For each={check(opened()!.report)}>{(c) => <li classList={{ bad: !c.ok }}>{c.ok ? "✓" : "!"} {c.text}</li>}</For>
            </ul>
          </Show>
          <Show when={!opened() && !busy()}><p class="land-drop">or drop a disc image anywhere</p></Show>
        </nav>
        <footer class="land-foot">
          <span><b class="btn-a">A</b> select</span>
          <Show when={opened()}><span><b class="btn-b">B</b> back</span></Show>
          <span class="land-note">Your files are read on this machine and never uploaded</span>
          <span class="land-credit">{ATTRIBUTION}<Show when={cityErr()}> · the city didn't load</Show></span>
        </footer>
      </Show>
      <Show when={report() && opened()}>
        {(o) => <div class="land-report"><Report opened={o()} onBack={() => setReport(false)} /></div>}
      </Show>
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
