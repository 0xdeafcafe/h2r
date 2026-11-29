// The site's one screen (docs/runtime/web-play.md): our menu over
// Amsterdam's real buildings (./city.ts). Before a disc it opens one, by
// picker or by drop; after, it offers Play (once the browser build can run
// the game), the tag browser and another disc. The disc report opens over
// it, so the city keeps drifting underneath.

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { listNav } from "./nav";
import { open, type Opened } from "./disc";
import { Report } from "./Report";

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
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);

  let stop: (() => void) | null = null;
  let gone = false;
  onMount(() => {
    import("./city")
      .then((m) => { if (!gone) stop = m.startCity(canvas); })
      .catch(() => setCityErr(true));
  });
  onCleanup(() => { gone = true; stop?.(); });

  async function take(files: File[], what: string) {
    if (!files.length) return;
    setErr(null);
    setBusy(what);
    try {
      setOpened(await open(files));
      nav.setSel(0);
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(null);
    }
  }

  const before: Item[] = [
    { label: "Open disc image", hint: "An .iso or .xiso of your own disc", go: () => isoInput.click() },
    { label: "Open game folder", hint: "A folder with default.xbe and the maps folder", go: () => dirInput.click() },
  ];
  const items = (): Item[] => {
    const o = opened();
    if (!o) return before;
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
          <ul role="listbox">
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
          <p class="land-hint">{busy() ? `${busy()}…` : items()[nav.sel()]?.hint}</p>
          <Show when={err()}><p class="land-err" role="alert">{err()}</p></Show>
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
