// The game screen: an original menu over an Amsterdam canal at night. Its
// items open a disc image or a game folder; both are read in a worker, on
// this machine (./disc.ts).

import { For, Show, createSignal } from "solid-js";
import { Skyline } from "./Skyline";
import { listNav } from "./nav";
import { open, type Opened } from "./disc";

type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

export function GameMenu(props: { onBack: () => void; onOpened: (o: Opened) => void }) {
  const [busy, setBusy] = createSignal<string | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;

  async function take(files: File[], what: string) {
    if (!files.length) return;
    setErr(null);
    setBusy(what);
    try {
      props.onOpened(await open(files));
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(null);
    }
  }

  const items: Item[] = [
    { label: "Open disc image", hint: "An .iso or .xiso of your own disc", go: () => isoInput.click() },
    { label: "Open game folder", hint: "A folder with default.xbe and the maps folder", go: () => dirInput.click() },
    { label: "Play", hint: "Needs the WebAssembly backend: not built yet", disabled: true, go: () => {} },
    { label: "Back to dashboard", hint: "", go: props.onBack },
  ];
  const nav = listNav({
    items: () => items,
    pick: (i) => items[i]?.go(),
    back: props.onBack,
    paused: () => busy() !== null,
  });

  return (
    <main
      class="game"
      classList={{ dragging: drag() }}
      onDragOver={(e) => { e.preventDefault(); setDrag(true); }}
      onDragLeave={() => setDrag(false)}
      onDrop={(e) => { e.preventDefault(); setDrag(false); void take([...(e.dataTransfer?.files ?? [])], "Reading what you dropped"); }}
    >
      <Skyline />
      <div class="game-veil" />
      <section class="game-menu">
        <h1 class="game-title">
          <span class="game-title-mark">h2r</span>
          <span class="game-title-sub">Halo 2, recompiled</span>
        </h1>
        <ul role="listbox" aria-label="Game menu">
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
        <p class="game-hint">{items[nav.sel()]?.hint}</p>
        <Show when={busy()}><p class="game-busy">{busy()}…</p></Show>
        <Show when={err()}><p class="game-err" role="alert">{err()}</p></Show>
      </section>
      <p class="game-note">Your files are read on this machine and never uploaded. You can also drop a disc image here.</p>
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
