// The first screen: the console-dashboard look of the Live web app (green
// light on black, glass orbs; its tokens come from ../web's theme.css).
// The one game on it is Halo 2; pick it to open the game screen.

import { For } from "solid-js";
import { listNav } from "./nav";

type Item = { label: string; note: string; disabled?: boolean; go?: () => void };

export function Dashboard(props: { onGame: () => void }) {
  const items: Item[] = [
    { label: "Halo 2", note: "Open your disc or game folder", go: props.onGame },
    { label: "Editor", note: "Edit your own maps' tags and save a patched copy", go: () => location.assign(`${import.meta.env.BASE_URL}editor/`) },
    { label: "Memory", note: "Nothing is kept: your files stay where they are", disabled: true },
  ];
  const nav = listNav({
    items: () => items,
    pick: (i) => items[i]?.go?.(),
  });
  return (
    <main class="dash">
      <header class="dash-top">
        <span class="dash-mark">h2r</span>
        <span class="dash-sub">in the browser</span>
      </header>
      <div class="dash-orb" aria-hidden="true">
        <div class="orb-core" />
        <div class="orb-ring r1" />
        <div class="orb-ring r2" />
      </div>
      <ul class="dash-blades" role="listbox" aria-label="Dashboard">
        <For each={items}>
          {(it, i) => (
            <li
              role="option"
              aria-selected={nav.sel() === i()}
              aria-disabled={it.disabled}
              classList={{ on: nav.sel() === i(), off: !!it.disabled }}
              onMouseEnter={() => !it.disabled && nav.setSel(i())}
              onClick={() => !it.disabled && it.go?.()}
            >
              <span class="blade-label">{it.label}</span>
              <span class="blade-note">{it.note}</span>
            </li>
          )}
        </For>
      </ul>
      <footer class="dash-foot">
        <span><kbd>↑</kbd><kbd>↓</kbd> move</span>
        <span><kbd>A</kbd>/<kbd>Enter</kbd> select</span>
        <span><kbd>B</kbd>/<kbd>Esc</kbd> back</span>
      </footer>
    </main>
  );
}
