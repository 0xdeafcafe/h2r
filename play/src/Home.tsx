// The site's one screen (docs/runtime/web-play.md): a living room around
// 2002 with an Xbox in it (./room.ts, docs/runtime/web-room.md), and our
// menu as the dashboard on its TV. Before a disc it opens one, by picker, by
// drop or by a click on the console; after, it offers Play (once the browser
// build can run the game), the tag browser and another disc. The disc report
// opens over it. The same menu is a plain list in the page, for a keyboard,
// a screen reader, and a browser that cannot draw the room.

import { For, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import type { Room } from "./room";
import { DISC_ROWS, phaseOf, setonShown, type Phase, type SetonBuild } from "./roomState";
import credits from "./roomCredits.json";
import { H2rMark } from "./H2rMark";
import { MenuMusic } from "./MenuMusic";
import { listNav } from "./nav";
import { open, type Opened, type Progress } from "./disc";
import { canBoot, check } from "./report";
import { Loading } from "./Loading";
import { LiftedGame } from "./LiftedGame";
import { liftedGameRequested } from "./liftedRun";
import { MenuScene } from "./MenuScene";
import { Report } from "./DiscReport";
import { canRemember, forget, last, discardLegacyScore, pickFolder, pickIso, reopen, type Remembered } from "./remember";

/** `row` is the item's name on the dashboard, where it differs from its label; `tip` is what the room's label says choosing it does. */
type Item = { label: string; row?: string; tip?: string; hint: string; disabled?: boolean; go: () => void };

const RULES = "https://www.xbox.com/en-US/developers/rules";
const REPO = "https://github.com/0xdeafcafe/h2r";
const SETON_KIM = "https://setonkim.com/xboxdashboard";
declare const __SETON__: SetonBuild;
/** Seton Kim's dashboard screens are on the TV (docs/runtime/web-room.md, "Seton Kim's screens"). */
const SETON = setonShown(__SETON__, location.search);
/** One line of the footer's credits (roomCredits.json). `for: "seton"` lists it only when his screens show. */
type Credit = { what: string; by: string; licence: string; href: string; licenceHref: string; for?: string };
/** A link out of the page, in a new tab. */
const visit = (href: string) => { window.open(href, "_blank", "noopener"); };
/** In development, `?room=disc` (or title, nodisc, reading, boot) shows the room in that phase without a disc. */
const DEMO = import.meta.env.DEV ? (new URLSearchParams(location.search).get("room") as Phase | null) : null;

export function Home() {
  let canvas!: HTMLCanvasElement;
  let main!: HTMLElement;
  let music: { toggle(): void } | undefined;
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  const [room, setRoom] = createSignal<Room>();
  const [roomReady, setRoomReady] = createSignal(false);
  const [roomErr, setRoomErr] = createSignal(false);
  const [quiet, setQuiet] = createSignal(false);
  const [lampOn, setLampOn] = createSignal(true);
  const [started, setStarted] = createSignal(false);
  const [opened, setOpened] = createSignal<Opened | null>(null);
  const [report, setReport] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [scene, setScene] = createSignal(false);
  const [lifted, setLifted] = createSignal(false);
  const [busy, setBusy] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<Progress | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);
  const [kept, setKept] = createSignal<Remembered | null>(null);

  let gone = false;
  onMount(() => {
    if (DEMO) {
      setStarted(DEMO !== "title");
      if (DEMO === "reading") { setBusy("Reading the disc image"); setProg({ step: "maps", done: 5, total: 13, current: "coagulation.map" }); }
      if (DEMO === "disc" || DEMO === "boot") void import("./roomDemo").then(({ demoDisc }) => { setOpened(demoDisc()); nav.setSel(0); });
    }
    void last().then(setKept);
    void discardLegacyScore();
    import("./room")
      .then(({ startRoom }) => {
        if (gone) return;
        const started = startRoom(canvas, main, {
          ready: () => setRoomReady(true),
          failed: () => { setRoomErr(true); setRoomReady(false); },
          hover: (row) => nav.setSel(row),
          pick: (row) => { if (!busy() && !items()[row]?.disabled) items()[row]?.go(); },
          act: (act) => {
            if (act === "start") setStarted(true);
            else if (act === "open") void choose(pickIso, isoInput, "Reading the disc image");
            else if (act === "lamp") setLampOn(!lampOn());
            else if (act === "github") visit(REPO);
            else if (act === "readme") visit(`${REPO}#readme`);
            else eject();
          },
        });
        setQuiet(started.sound.muted);
        setRoom(started);
        if (import.meta.env.DEV) (window as unknown as { h2rRoom?: Room }).h2rRoom = started;
      })
      .catch(() => setRoomErr(true));
  });
  onCleanup(() => { gone = true; room()?.stop(); });
  createEffect(() => room()?.cover(report() || scene() || lifted()));
  createEffect(() => room()?.lamp(lampOn()));
  const live = () => roomReady() && !roomErr();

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
      { label: "Open disc image", tip: "open your disc", hint: "An .iso or .xiso of your own disc", go: () => void choose(pickIso, isoInput, "Reading the disc image") },
      { label: "Open game folder", tip: "open your game folder", hint: "A folder with default.xbe and the maps folder", go: () => void choose(pickFolder, dirInput, "Reading the game folder") },
    ];
    const editor: Item = { label: "Editor", tip: "open the editor", hint: "Edit your own maps' tags, in the browser", go: () => { location.href = "/editor/"; } };
    if (!r) return [...open, editor];
    return [
      { label: "Continue", tip: `continue ${r.name}`, hint: `Your last ${r.kind === "iso" ? "disc image" : "game folder"}: ${r.name}`, go: () => void resume(r) },
      ...open,
      editor,
      { label: "Clear Continue", hint: `Take ${r.name} off Continue (the file itself stays where it is)`, go: () => { void forget(); setKept(null); nav.setSel(0); } },
    ];
  };
  const eject = () => { setOpened(null); setLoading(false); nav.setSel(0); };
  const items = (): Item[] => {
    if (!started()) return [{ label: "Press start to continue", tip: "press start", hint: "Enter, Space or A", go: () => setStarted(true) }];
    const o = opened();
    if (!o) return before();
    return [
      { label: "Play", row: DISC_ROWS.play, tip: "play Halo 2", hint: canBoot(o.report) ? "Load the game from your disc" : "This disc can't boot yet (see below)", disabled: !canBoot(o.report), go: () => (liftedGameRequested(location.search) ? setLifted(true) : setLoading(true)) },
      { label: "Browse tags", row: DISC_ROWS.tags, tip: "browse the disc's tags", hint: `${o.report.maps.length} maps on this disc`, go: () => setReport(true) },
      { label: "Music", row: DISC_ROWS.music, tip: "menu music on or off", hint: "Turn the menu music on or off", go: () => music?.toggle() },
      { label: "h2 live", row: DISC_ROWS.live, tip: "visit h2 live", hint: "Games, players and maps at live.forbes.red", go: () => { location.href = "https://live.forbes.red/"; } },
      { label: "Open another disc", row: DISC_ROWS.another, tip: "open another disc", hint: "Pick a different image or folder", go: eject },
    ];
  };
  const nav = listNav({
    items,
    pick: (i) => items()[i]?.go(),
    back: () => { if (opened()) setOpened(null); else setStarted(false); nav.setSel(0); },
    startSelects: () => !started(),
    paused: () => busy() !== null || report() || (loading() && !!opened()) || scene() || (lifted() && !!opened()),
  });

  // The room follows the page: its phase, the dashboard's rows, the selection, how far a read has got.
  createEffect(() => {
    const o = opened(), p = prog(), sel = nav.sel();
    const phase = phaseOf({ started: started(), busy: busy() !== null, opened: !!o, booting: loading() || scene() || lifted() || DEMO === "boot" });
    const notes: Record<Phase, string> = {
      title: "Press start",
      nodisc: "Insert a disc, or drop one on the page",
      reading: stepText(),
      disc: o ? `${o.report.source === "iso" ? "Disc image" : "Game folder"}  ·  ${o.report.maps.length} maps` : "",
      boot: "",
    };
    room()?.set({
      phase,
      rows: items().map((it) => ({ label: (it.row ?? (started() ? it.label : "Press start")).toUpperCase(), off: it.disabled, plain: it.label, tip: it.tip, hint: it.hint })),
      sel,
      title: o ? "Halo 2" : "",
      note: notes[phase],
      progress: p && p.step === "maps" && p.total > 0 ? p.done / p.total : null,
    });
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

  const warnings = () => {
    const disc = opened();
    return disc ? check(disc.report).filter(result => !result.ok) : [];
  };

  let dragDepth = 0;
  return (
    <main
      ref={main}
      class="land"
      classList={{ dragging: drag(), "land-title": !started(), "land-live": live(), "land-disc": !!opened() }}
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
      <canvas ref={canvas} class="land-room" classList={{ ready: live() }} aria-hidden="true" />
      <Show when={drag()}><p class="land-drop-message">Drop to open your disc</p></Show>
      <div class="land-shade" aria-hidden="true" />
      <Show when={!report() && !(loading() && opened()) && !(lifted() && opened()) && DEMO !== "boot"}>
        <nav class="land-menu" aria-label="Main menu">
          <header class="land-head">
            <h1 class="land-mark" aria-label="H2R"><H2rMark /></h1>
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
          <p id="land-hint" class="land-hint"><b>{busy() ? "" : items()[nav.sel()]?.label}</b> {busy() ? "" : items()[nav.sel()]?.hint}</p>
          <Show when={err()}><p class="land-err" role="alert">{err()}</p></Show>
          <Show when={warnings().length && !busy()}>
            <ul class="checks">
              <For each={warnings()}>{(c) => <li class="bad">{c.text}</li>}</For>
            </ul>
          </Show>

        </nav>

      </Show>
      <Show when={report() && opened()}>
        {(o) => <div class="land-report"><Report opened={o()} onBack={() => setReport(false)} /></div>}
      </Show>
      <Show when={loading() && opened()}>
        {(o) => <div class="land-report land-boot"><Loading opened={o()} onBack={() => setLoading(false)} onDone={() => { setLoading(false); setScene(true); }} /></div>}
      </Show>
      <Show when={scene() && opened()}>
        {(o) => <MenuScene opened={o()} onBack={() => setScene(false)} />}
      </Show>
      <Show when={lifted() && opened()}>
        {(o) => <div class="land-report"><LiftedGame opened={o()} onBack={() => setLifted(false)} /></div>}
      </Show>
      <footer class="land-foot" onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") e.stopPropagation(); }}>
        <MenuMusic started={started()} control={(api) => { music = api; }} />
        <Show when={room()}>
          {(r) => (
            <button type="button" class="land-music" aria-label="Room sound" aria-pressed={!quiet()}
              title={quiet() ? "Turn the TV and console sounds on" : "Turn the TV and console sounds off"}
              onClick={() => { r().sound.mute(!quiet()); setQuiet(!quiet()); }}>
              <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
                <rect x="3" y="5" width="18" height="13" rx="2" /><path d="M8 21h8" />
                <Show when={quiet()}><path d="M8 9l8 5m0-5l-8 5" /></Show>
              </svg>
              <span>TV sound</span>
            </button>
          )}
        </Show>
        <Show when={room()}>
          {(r) => (
            <button type="button" class="land-music" aria-label="Lamp" aria-pressed={lampOn()}
              title={lampOn() ? "Switch the room's lamp off" : "Switch the room's lamp on"}
              onClick={() => { setLampOn(!lampOn()); r().sound.cue("move"); }}>
              <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
                <path d="M8 3h8l3 9H5z" /><path d="M12 12v8m-4 0h8" />
                <Show when={!lampOn()}><path d="M5 5l14 12" /></Show>
              </svg>
              <span>Lamp</span>
            </button>
          )}
        </Show>
        <a class="land-link" href={REPO}>GitHub</a>
        <a class="land-link" href={`${REPO}#readme`}>Readme</a>
        <Show when={roomErr()}><span role="status">3D room unavailable</span></Show>
        <Show when={SETON}>
          <span class="land-seton">Dashboard design by <a href={SETON_KIM}>Seton Kim</a>, used with his permission</span>
        </Show>
        <p class="land-notice">
          Halo 2 © Microsoft Corporation. h2r was created under Microsoft's <a href={RULES}>"Game Content Usage Rules"</a> using
          assets from Halo 2, and it is not endorsed by or affiliated with Microsoft.
        </p>
        <details class="land-credits">
          <summary>Credits</summary>
          <ul>
            <For each={(credits as Credit[]).filter((c) => c.for !== "seton" || SETON)}>
              {(c) => <li><a href={c.href}>{c.what}</a> by {c.by} · <a href={c.licenceHref}>{c.licence}</a></li>}
            </For>
          </ul>
        </details>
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
