// The dashboard's main menu: the replica of the original dashboard's
// (src/xdash/, docs/live/web/xdash.md) on a canvas behind the page, filling
// the window. The page's own buttons sit over its bars, unseen, for the
// pointer and for screen readers (a click turns to the item and opens it;
// hovering turns nothing, so the bars never move out from under it); the
// keyboard and pads drive it through Dashboard.tsx.

import { For, createEffect, on, onCleanup, onMount, type JSX } from "solid-js";
import { createXdash, type Xdash } from "../xdash/scene";
import "../styles/dash-xdash.css";

export interface XdashMenuApi {
  /** The A button: the select pod lights. */
  press(): void;
}

export default function XdashMenu(props: {
  words: readonly string[];
  labels: readonly string[];
  selected: number;
  /** The first time the menu shows: fly it in. */
  attract: boolean;
  onFocus: (i: number) => void;
  onPick: (i: number) => void;
  bind?: (api: XdashMenuApi) => void;
  /** Shown under the orb, following it. */
  children?: JSX.Element;
}) {
  let canvas!: HTMLCanvasElement;
  let below!: HTMLDivElement;
  const hits: HTMLButtonElement[] = [];
  let x: Xdash | null = null;

  onMount(() => {
    const dash = createXdash(canvas, props.words);
    x = dash;
    dash.select(props.selected);
    if (props.attract && !matchMedia("(prefers-reduced-motion: reduce)").matches) dash.attract();
    props.bind?.({ press: () => dash.press() });

    const fit = () => dash.resize(canvas.clientWidth || innerWidth, canvas.clientHeight || innerHeight);
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(canvas);

    const t0 = performance.now();
    let raf = 0;
    const frame = (t: number) => {
      dash.render((t - t0) / 1000);
      // The page's buttons follow the bars.
      dash.bars().forEach((b, i) => {
        const el = hits[i];
        if (!el) return;
        el.style.left = `${b.x0 * 100}%`;
        el.style.top = `${b.y0 * 100}%`;
        el.style.width = `${(b.x1 - b.x0) * 100}%`;
        el.style.height = `${(b.y1 - b.y0) * 100}%`;
      });
      // Centred under the orb, a little wider than it.
      const o = dash.orb(), mid = (o.x0 + o.x1) / 2, w = Math.max(0.3, (o.x1 - o.x0) * 1.6);
      below.style.left = `${(mid - w / 2) * 100}%`;
      below.style.width = `${w * 100}%`;
      below.style.top = `${o.y1 * 100}%`;
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    onCleanup(() => { cancelAnimationFrame(raf); watch.disconnect(); dash.dispose(); x = null; });
  });

  createEffect(on(() => props.words.join("\n"), () => { x?.setItems(props.words); x?.select(props.selected); }, { defer: true }));
  createEffect(on(() => props.selected, (i) => x?.select(i), { defer: true }));

  return (
    <div class="dx-xdash">
      <canvas ref={canvas} class="dx-xdash-canvas" aria-hidden="true" />
      <nav class="dx-xdash-hits" aria-label="Dashboard">
        <For each={props.labels}>
          {(label, i) => (
            <button
              ref={(el) => { hits[i()] = el; }}
              class="dx-xdash-hit"
              aria-current={props.selected === i() ? "true" : undefined}
              onFocus={() => props.onFocus(i())}
              onClick={() => props.onPick(i())}
            >
              <span class="dx-xdash-label">{label}</span>
            </button>
          )}
        </For>
      </nav>
      <div ref={below} class="dx-xdash-below">{props.children}</div>
    </div>
  );
}
