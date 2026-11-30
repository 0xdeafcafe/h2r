// The dashboard's main menu and the Games screen behind it: the replica of
// the original dashboard's (src/xdash/, docs/live/web/xdash.md) on a canvas
// behind the page, filling the window. It stays up across the two, so going
// between them is the retail level change (the camera's flight and the
// crossfade). The page's own buttons sit over its bars, unseen, for the
// pointer and for screen readers (a click turns to the item and opens it;
// hovering turns nothing, so the bars never move out from under it); the
// keyboard and pads drive it through Dashboard.tsx.

import * as THREE from "three";
import { For, Show, createEffect, on, onCleanup, onMount, type JSX } from "solid-js";
import type { GamesInput, GamesModel, GamesOutcome } from "../xdash/games";
import { createXdash, type Xdash } from "../xdash/scene";
import "../styles/dash-xdash.css";

export interface XdashMenuApi {
  /** The A button: the select pod lights. */
  press(): void;
  /** Input on the Games screen; none while the camera moves between screens. */
  games(input: GamesInput): GamesOutcome;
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
  /** A game's picture to hold in the orb's glass (a URL), or none for the X. */
  art?: string | null;
  /** The orb as a button (a game to go straight into), or not one. */
  orb?: { label: string; onPick: () => void } | null;
  /** The screen shown: the main menu, or the Games screen behind it. */
  screen?: "menu" | "games";
  /** What the Games screen shows. */
  games?: GamesModel;
}) {
  let canvas!: HTMLCanvasElement;
  let orbHit: HTMLButtonElement | undefined;
  let below!: HTMLDivElement;
  const hits: HTMLButtonElement[] = [];
  let x: Xdash | null = null;

  onMount(() => {
    const dash = createXdash(canvas, props.words);
    x = dash;
    // The page's clock, which the room's TV keeps too (src/halo2/dashboard.ts),
    // so the menu sways and drifts alike on either side of the glass.
    dash.update(performance.now() / 1000);
    dash.select(props.selected);
    if (props.attract && !matchMedia("(prefers-reduced-motion: reduce)").matches) dash.attract();
    if (props.games) dash.games().setModel(props.games);
    // Straight onto the Games screen (its address loaded): no flight.
    if (props.screen === "games") { dash.goTo("games"); dash.update(performance.now() / 1000 + 2); }
    props.bind?.({
      press: () => dash.press(),
      games: (input) => (dash.moving || dash.screen !== "games" ? { kind: "none" } : dash.games().act(input, performance.now() / 1000)),
    });

    const fit = () => dash.resize(canvas.clientWidth || innerWidth, canvas.clientHeight || innerHeight);
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(canvas);

    let raf = 0;
    const frame = (t: number) => {
      dash.render(t / 1000);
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
      if (orbHit) {
        // The ball, a little inside the orb's whole box (its rings and claws reach past it).
        const inset = 0.2, bw = o.x1 - o.x0, bh = o.y1 - o.y0;
        orbHit.style.left = `${(o.x0 + bw * inset) * 100}%`;
        orbHit.style.top = `${(o.y0 + bh * inset) * 100}%`;
        orbHit.style.width = `${bw * (1 - 2 * inset) * 100}%`;
        orbHit.style.height = `${bh * (1 - 2 * inset) * 100}%`;
      }
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    onCleanup(() => { cancelAnimationFrame(raf); watch.disconnect(); dash.dispose(); x = null; });
  });

  createEffect(on(() => props.words.join("\n"), () => { x?.setItems(props.words); x?.select(props.selected); }, { defer: true }));
  createEffect(on(() => props.selected, (i) => x?.select(i), { defer: true }));
  createEffect(on(() => props.screen ?? "menu", (s) => x?.goTo(s), { defer: true }));
  createEffect(() => { const m = props.games; if (m && x) x.games().setModel(m); });
  const onMenu = () => (props.screen ?? "menu") === "menu";
  // The game's picture in the glass: loaded once per URL, shown as the
  // replica's colours are, untouched (it writes display colours).
  let shownArt: THREE.Texture | null = null;
  createEffect(on(() => props.art, (url) => {
    if (!url) { x?.orbArt(null); return; }
    new THREE.TextureLoader().load(url, (t) => {
      if (props.art !== url || !x) { t.dispose(); return; }
      shownArt?.dispose();
      shownArt = t;
      x.orbArt(t);
    });
  }));
  onCleanup(() => shownArt?.dispose());

  return (
    <div class="dx-xdash">
      <canvas ref={canvas} class="dx-xdash-canvas" aria-hidden="true" />
      <nav class="dx-xdash-hits" aria-label="Dashboard" style={{ display: onMenu() ? undefined : "none" }}>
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
      <div ref={below} class="dx-xdash-below" style={{ display: onMenu() ? undefined : "none" }}>{props.children}</div>
      <Show when={onMenu() && props.orb}>
        {(o) => (
          <button ref={(el) => { orbHit = el; }} class="dx-xdash-hit dx-xdash-orb" onClick={() => o().onPick()}>
            <span class="dx-xdash-label">{o().label}</span>
          </button>
        )}
      </Show>
    </div>
  );
}
