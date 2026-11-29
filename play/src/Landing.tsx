// The screen once a disc or folder has opened: our menu over Amsterdam's
// real buildings (./city.ts). Play starts the game once the browser build
// can run it (docs/runtime/web-play.md, "Playing in the browser").

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { listNav } from "./nav";
import type { Opened } from "./disc";

type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

const ATTRIBUTION = "Buildings: 3D Basisvoorziening, Kadaster / PDOK, CC BY 4.0";

export function Landing(props: { opened: Opened; onTags: () => void; onOther: () => void; onDash: () => void }) {
  let canvas!: HTMLCanvasElement;
  const [cityErr, setCityErr] = createSignal(false);
  let stop: (() => void) | null = null;
  let gone = false;
  onMount(() => {
    import("./city")
      .then((m) => { if (!gone) stop = m.startCity(canvas); })
      .catch(() => setCityErr(true));
  });
  onCleanup(() => { gone = true; stop?.(); });

  const x = props.opened.report.xbe;
  const items: Item[] = [
    { label: "Play", hint: "Starts the game once the browser build can run it", disabled: true, go: () => {} },
    { label: "Browse tags", hint: `${props.opened.report.maps.length} maps on this disc`, go: props.onTags },
    { label: "Open another disc", hint: "Pick a different image or folder", go: props.onOther },
    { label: "Dashboard", hint: "", go: props.onDash },
  ];
  const nav = listNav({ items: () => items, pick: (i) => items[i]?.go(), back: props.onOther });

  return (
    <main class="land">
      <canvas ref={canvas} class="land-city" aria-hidden="true" />
      <div class="land-shade" />
      <nav class="land-menu" aria-label="Main menu">
        <header class="land-head">
          <span class="land-mark">h2r</span>
          <span class="land-disc">{x ? `${x.title_name} · ${x.title_id}` : "game files"}</span>
        </header>
        <ul role="listbox">
          <For each={items}>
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
        <p class="land-hint">{items[nav.sel()]?.hint}</p>
      </nav>
      <footer class="land-foot">
        <span><b class="btn-a">A</b> select</span>
        <span><b class="btn-b">B</b> back</span>
        <span class="land-credit">{ATTRIBUTION}<Show when={cityErr()}> · the city didn't load</Show></span>
      </footer>
    </main>
  );
}
