// The site's one screen (docs/apps/h2-web/web-play.md): a living room around
// 2002 with an Xbox in it (./room.ts, docs/apps/h2-web/web-room.md). The room's
// things are the menu: a click on the Xbox opens your Halo 2 ISO, on the
// game case or the TV continues with the one you opened last, on the PC
// starts the editor. A disc going in takes the camera to the TV, where the
// dashboard shows each step of the game coming up; the game's own picture
// then fades in on the glass and grows to fill the window. The editor comes
// up from the PC's monitor, after its BIOS, by a view transition. Back, at any point,
// returns to the room. The same actions are a plain list in the page, for a
// keyboard, a screen reader, and a browser that cannot draw the room.

import { For, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import type { Room, ScreenRect } from "./room";
import { IDLE_SECONDS, inRoom, phaseOf, type Phase, type Row } from "./roomState";
import { listNav } from "./nav";
import { open, type Opened, type Progress } from "./disc";
import { canBoot, check } from "./report";
import { Loading } from "./Loading";
import { LiftedGame, type GameStage } from "./LiftedGame";
import { menuSceneRequested } from "./liftedRun";
import { MenuScene } from "./MenuScene";
import { Report } from "./DiscReport";
import { BIOS_SECONDS } from "./bios";
import { canRemember, forget, last, discardLegacyScore, pickFolder, pickIso, reopen, type Remembered } from "./remember";

/** One action in the page's list; `hint` describes it to a screen reader. */
type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

const REPO = "https://github.com/0xdeafcafe/h2r";
/** A link out of the page, in a new tab. */
const visit = (href: string) => { window.open(href, "_blank", "noopener"); };
/** In development, `?room=title|reading|disc|boot|editor` shows the room in that phase with a stand-in disc. */
const DEMO = import.meta.env.DEV ? (new URLSearchParams(location.search).get("room") as Phase | null) : null;

/** The steps a disc goes through on the TV, in order (the setup screen's bars). */
const STEPS = ["READ THE DISC", "FETCH THE RUNTIME", "LIFT DEFAULT.XBE", "START HALO 2"] as const;
const STEP_OF: Record<GameStage, number> = { fetch: 1, lift: 2, boot: 3, picture: 4 };

/** Seconds the page's picture takes to fade in on the glass, to settle into
 * the window once full (liftedGame.css, `.land-game`), and at most for the
 * camera to go into the glass (room.ts, `into`) before the picture takes the window anyway. */
const ARRIVE = { fade: 1.1, grow: 0.9, into: 3 } as const;

export function Home() {
  let canvas!: HTMLCanvasElement;
  let main!: HTMLElement;
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  const [room, setRoom] = createSignal<Room>();
  const [roomReady, setRoomReady] = createSignal(false);
  const [roomErr, setRoomErr] = createSignal(false);
  const [quiet, setQuiet] = createSignal(false);
  const [lampOn, setLampOn] = createSignal(true);
  // The page opens idle: the room comes on by itself, and the first key or click wakes the menu.
  const [idle, setIdle] = createSignal(!DEMO || DEMO === "title");
  const [opened, setOpened] = createSignal<Opened | null>(null);
  const [report, setReport] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [scene, setScene] = createSignal(false);
  const [lifted, setLifted] = createSignal(false);
  const [editor, setEditor] = createSignal(DEMO === "editor");
  const [busy, setBusy] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<Progress | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drag, setDrag] = createSignal(false);
  const [kept, setKept] = createSignal<Remembered | null>(null);
  /** How far the game has come up (LiftedGame's stages). */
  const [stage, setStage] = createSignal<GameStage | null>(null);
  /** Where the PC's glass is in the window as the page leaves for the editor. */
  const [monitor, setMonitor] = createSignal<(ScreenRect & { picture: string }) | null>(null);
  /** Where the game's or the editor's picture is: not shown, on the glass, or filling the window. */
  const [shown, setShown] = createSignal<"off" | "glass" | "full">("off");
  const [glass, setGlass] = createSignal<ScreenRect | null>(null);
  /** The keys, not the pointer, moved last: the chosen action's words show. */
  const [keyed, setKeyed] = createSignal(false);
  const timers: ReturnType<typeof setTimeout>[] = [];
  const later = (seconds: number, f: () => void) => { timers.push(setTimeout(f, seconds * 1000)); };

  let gone = false;
  onMount(() => {
    if (DEMO === "reading") { setBusy("Reading the disc image"); setProg({ step: "maps", done: 5, total: 13, current: "coagulation.map" }); }
    if (DEMO === "disc" || DEMO === "boot") void import("./roomDemo").then(({ demoDisc }) => { setOpened(demoDisc()); if (DEMO === "boot") setStage("lift"); });
    void last().then(setKept);
    void discardLegacyScore();
    import("./room")
      .then(({ startRoom }) => {
        if (gone) return;
        const started = startRoom(canvas, main, {
          ready: () => setRoomReady(true),
          failed: () => { setRoomErr(true); setRoomReady(false); },
          act: (act) => {
            if (busy()) return;
            if (act === "open") void choose(pickIso, isoInput, "Reading the disc image");
            else if (act === "continue") { const r = kept(); if (r) void resume(r); }
            else if (act === "editor") startEditor();
            else if (act === "lamp") setLampOn(!lampOn());
            else if (act === "github") visit(REPO);
            else if (act === "readme") visit(`${REPO}#readme`);
          },
        });
        setQuiet(started.sound.muted);
        setRoom(started);
        if (import.meta.env.DEV) (window as unknown as { h2rRoom?: Room }).h2rRoom = started;
      })
      .catch(() => setRoomErr(true));

    // Left alone a while, the room sits back and asks for start; anything wakes it.
    let lastTouch = performance.now();
    const touch = () => { lastTouch = performance.now(); if (idle()) setIdle(false); };
    const keyTouch = (e: KeyboardEvent) => { touch(); if (e.key.startsWith("Arrow") || e.key === "Tab") setKeyed(true); };
    const pointerTouch = () => { touch(); setKeyed(false); };
    addEventListener("keyup", keyTouch);
    addEventListener("pointermove", pointerTouch);
    addEventListener("pointerdown", pointerTouch);
    const watch = setInterval(() => {
      const pads = typeof navigator.getGamepads === "function" ? navigator.getGamepads() : [];
      if (pads.some((p) => p?.buttons.some((b) => b.pressed))) touch();
      if (!idle() && inRoom(phase()) && performance.now() - lastTouch > IDLE_SECONDS * 1000) setIdle(true);
    }, 500);
    // Back from the editor, the page comes back as it was left: at the PC. Sit back in the room.
    const shownAgain = (e: PageTransitionEvent) => { if (e.persisted && editor()) later(1, back); };
    addEventListener("pageshow", shownAgain);
    onCleanup(() => {
      removeEventListener("pageshow", shownAgain);
      removeEventListener("keyup", keyTouch);
      removeEventListener("pointermove", pointerTouch);
      removeEventListener("pointerdown", pointerTouch);
      clearInterval(watch);
    });
  });
  onCleanup(() => { gone = true; timers.forEach(clearTimeout); room()?.stop(); });
  createEffect(() => room()?.cover(report() || scene() || shown() === "full"));
  createEffect(() => room()?.sound.hush(shown() !== "off"));
  createEffect(() => room()?.lamp(lampOn()));
  const live = () => roomReady() && !roomErr();

  /** A read started for a visit that has since gone Back: its disc is dropped. */
  let readId = 0;
  async function take(files: File[], what: string) {
    if (!files.length || busy()) return;
    const id = ++readId;
    setErr(null);
    setBusy(what);
    setProg(null);
    try {
      const disc = await open(files, setProg);
      if (id !== readId) return;
      setOpened(disc);
      void last().then(setKept);
      if (canBoot(disc.report)) play();
    } catch (e) {
      if (id === readId) setErr((e as Error).message);
    } finally {
      if (id === readId) { setBusy(null); setProg(null); }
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

  /** The disc is in and can boot: the game comes up on the TV. */
  function play() {
    setStage(null);
    if (menuSceneRequested(location.search)) setLoading(true);
    else setLifted(true);
  }

  /** Lay the page's picture on a screen's glass, fade it in, then grow it to fill the window. */
  function arrive(which: "tv" | "pc") {
    setGlass(room()?.screenRect(which) ?? null);
    setShown("glass");
    // The camera still sways a little: the picture follows the glass each frame until it grows.
    const follow = () => {
      if (shown() !== "glass") return;
      setGlass(room()?.screenRect(which) ?? glass());
      requestAnimationFrame(follow);
    };
    requestAnimationFrame(follow);
    // Faded in, the camera goes into the glass until it covers the window,
    // the picture growing with it, and then the picture is the window's.
    later(ARRIVE.fade, () => {
      if (shown() !== "glass") return;
      room()?.into(which);
      const inside = () => {
        if (shown() !== "glass") return;
        const g = room()?.screenRect(which);
        if (!g || (g.left <= 0.5 && g.top <= 0.5 && g.left + g.width >= innerWidth - 0.5 && g.top + g.height >= innerHeight - 0.5)) setShown("full");
        else requestAnimationFrame(inside);
      };
      requestAnimationFrame(inside);
      later(ARRIVE.into, () => { if (shown() === "glass") setShown("full"); });
    });
  }

  function onStage(next: GameStage) {
    setStage(next);
    if (next === "picture") arrive("tv");
  }

  /** The PC: the camera glides to its monitor, the BIOS runs, then the page
   * goes to the editor. The monitor's glass and the editor's canvas share a
   * view transition's name (`monitor`, styles.css and editor/index.html), so
   * the browser grows the one into the other, and Back shrinks it again. */
  function startEditor() {
    setEditor(true);
    room()?.pc(true);
    later(BIOS_SECONDS, () => {
      const r = room(), rect = r?.screenRect("pc");
      setMonitor(r && rect ? { ...rect, picture: r.pcPicture() } : null);
      // A frame for the glass to be drawn where it is before the page goes.
      requestAnimationFrame(() => requestAnimationFrame(() => { location.href = `${import.meta.env.BASE_URL}editor/index.html`; }));
    });
  }

  /** Back to the room as it was before: the disc out, the game or the editor gone. */
  function back() {
    readId++;
    timers.forEach(clearTimeout);
    timers.length = 0;
    setShown("off");
    setGlass(null);
    room()?.into(null);
    setLifted(false);
    setLoading(false);
    setScene(false);
    setReport(false);
    setStage(null);
    setBusy(null);
    setProg(null);
    setOpened(null);
    setEditor(false);
    setMonitor(null);
    room()?.pc(false);
    nav.setSel(0);
  }

  const items = (): Item[] => {
    const o = opened();
    if (o) {
      return [
        { label: "Browse tags", hint: `${o.report.maps.length} maps on this disc`, go: () => setReport(true) },
        { label: "Back", hint: "Take the disc out", go: back },
      ];
    }
    const r = kept();
    const list: Item[] = [
      { label: "Open your Halo 2 ISO", hint: "An .iso or .xiso of your own disc", go: () => void choose(pickIso, isoInput, "Reading the disc image") },
      { label: "Open a game folder", hint: "A folder with default.xbe and the maps folder", go: () => void choose(pickFolder, dirInput, "Reading the game folder") },
      { label: "Open the editor", hint: "Edit your own maps' tags, in the browser", go: startEditor },
    ];
    if (!r) return list;
    return [
      { label: `Continue with ${r.name}`, hint: `The ${r.kind === "iso" ? "disc image" : "game folder"} you opened last`, go: () => void resume(r) },
      ...list,
      { label: "Forget it", hint: `Take ${r.name} off Continue (the file itself stays where it is)`, go: () => { void forget(); setKept(null); nav.setSel(0); } },
    ];
  };
  const nav = listNav({
    items,
    pick: (i) => items()[i]?.go(),
    back: () => { if (!inRoom(phase())) back(); },
    // Waking from idle takes the first key; the game and the editor take theirs once they fill the window.
    paused: () => idle() || report() || shown() === "full" || (loading() && !!opened()) || scene(),
  });

  const phase = (): Phase => phaseOf({ idle: idle(), busy: busy() !== null, opened: !!opened(), booting: loading() || scene() || lifted() || DEMO === "boot", editor: editor() });

  /** The setup screen's steps, with the one under way. */
  const steps = (): { rows: Row[]; sel: number } => {
    const p = phase();
    const at = p === "reading" ? 0 : p === "disc" ? (opened() && canBoot(opened()!.report) ? 1 : 0) : STEP_OF[stage() ?? "fetch"];
    const stuck = p === "disc" && !canBoot(opened()!.report);
    return { rows: STEPS.map((label, i) => ({ label, done: i < at || (stuck && i === 0), off: i > at })), sel: at };
  };

  // The room follows the page: its phase, the steps, how far a read has got, the disc it remembers.
  createEffect(() => {
    const o = opened(), p = prog(), ph = phase();
    const { rows, sel } = steps();
    const notes: Record<Phase, string> = {
      title: "",
      nodisc: "",
      editor: "",
      reading: stepText(),
      disc: o && !canBoot(o.report) ? (warnings()[0]?.text ?? "This disc can't boot yet") : "",
      boot: stage() === "lift" ? "The first time takes a while" : "",
    };
    room()?.set({
      phase: ph,
      rows: inRoom(ph) || ph === "editor" ? [] : rows,
      sel,
      title: o?.report.xbe?.title_name ?? "",
      note: notes[ph],
      progress: p && p.step === "maps" && p.total > 0 ? p.done / p.total : null,
      remembered: kept()?.name ?? null,
    });
  });

  const stepText = () => {
    const p = prog();
    if (!p) return "Starting";
    if (p.step === "starting") return p.current ? `Opening ${p.current}` : "Opening";
    if (p.step === "executable") return "Reading the executable";
    if (p.done >= p.total) return "Done";
    return `Map ${p.done + 1} of ${p.total} · ${p.current}`;
  };
  const pct = () => {
    const p = prog();
    if (!p || p.step !== "maps" || p.total === 0) return 100;
    return Math.round((p.done / p.total) * 100);
  };

  const warnings = () => {
    const disc = opened();
    return disc ? check(disc.report).filter(result => !result.ok) : [];
  };

  /** The one line under the room: press start when it sits idle, the chosen action while the keys move. */
  const line = () => {
    if (idle()) return "Press start";
    if (!keyed() || !inRoom(phase())) return "";
    return items()[nav.sel()]?.label ?? "";
  };

  /** The page's picture laid on the glass: the window's box scaled onto the screen's. */
  const placed = () => {
    const g = glass();
    if (shown() === "full" || !g) return {};
    return { transform: `translate(${g.left}px, ${g.top}px) scale(${g.width / innerWidth}, ${g.height / innerHeight})` };
  };

  let dragDepth = 0;
  return (
    <main
      ref={main}
      class="land"
      classList={{ dragging: drag(), "land-title": idle(), "land-live": live(), "land-waiting": !roomReady() && !roomErr(), "land-disc": !!opened() }}
      onDragEnter={(e) => {
        if (e.dataTransfer?.types.includes("Files")) { dragDepth++; setDrag(true); }
      }}
      onDragOver={(e) => e.preventDefault()}
      onDragLeave={() => { if (dragDepth > 0 && --dragDepth === 0) setDrag(false); }}
      onDrop={(e) => {
        e.preventDefault();
        dragDepth = 0;
        setDrag(false);
        if (inRoom(phase())) void take([...(e.dataTransfer?.files ?? [])], "Reading what you dropped");
      }}
    >
      <canvas ref={canvas} class="land-room" classList={{ ready: live() }} aria-hidden="true" />
      <Show when={drag()}><p class="land-drop-message">Drop your Halo 2 ISO</p></Show>
      <div class="land-shade" aria-hidden="true" />
      <Show when={!report() && shown() !== "full" && !(loading() && opened()) && DEMO !== "boot"}>
        <nav class="land-menu" aria-label="Main menu">
          <h1 class="land-sr-only">H2R</h1>
          <Show when={busy()}>
            <div class="load" role="status" aria-live="polite">
              <p class="load-what">{busy()}</p>
              <div class="load-bar"><i style={{ width: `${pct()}%` }} classList={{ sweep: !prog() || prog()!.step !== "maps" }} /></div>
              <p class="load-file">{stepText()}</p>
            </div>
          </Show>
          <ul class="land-options" aria-label="Choose an action" aria-busy={!!busy()} hidden={!!busy() || (!inRoom(phase()) && !opened())}>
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
          <p id="land-hint" class="land-hint" aria-live="polite">{line()}</p>
          <Show when={err()}><p class="land-err" role="alert">{err()}</p></Show>
        </nav>
      </Show>
      <Show when={!inRoom(phase()) && shown() !== "full" && !report()}>
        <button type="button" class="land-back" onClick={back}>Back</button>
      </Show>
      <Show when={report() && opened()}>
        {(o) => <div class="land-report"><Report opened={o()} onBack={() => setReport(false)} /></div>}
      </Show>
      <Show when={loading() && opened()}>
        {(o) => <div class="land-report land-boot"><Loading opened={o()} onBack={back} onDone={() => { setLoading(false); setScene(true); }} /></div>}
      </Show>
      <Show when={scene() && opened()}>
        {(o) => <MenuScene opened={o()} onBack={back} />}
      </Show>
      <Show when={lifted() && opened()}>
        {(o) => (
          <div class="land-game" classList={{ "land-game-on": shown() !== "off", "land-game-glass": shown() === "glass", "land-game-full": shown() === "full" }} style={placed()}>
            <LiftedGame opened={o()} quiet onBack={back} onStage={onStage} />
          </div>
        )}
      </Show>
      <Show when={monitor()}>
        {(m) => <div class="land-monitor" aria-hidden="true" style={{ left: `${m().left}px`, top: `${m().top}px`, width: `${m().width}px`, height: `${m().height}px`, "background-image": `url(${m().picture})` }} />}
      </Show>
      <footer class="land-foot" onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") e.stopPropagation(); }}>
        <Show when={room()}>
          {(r) => (
            <button type="button" class="land-music" aria-label="Room sound" aria-pressed={!quiet()}
              title={quiet() ? "Turn the room's sound on" : "Turn the room's sound off"}
              onClick={() => { r().sound.mute(!quiet()); setQuiet(!quiet()); }}>
              <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
                <rect x="3" y="5" width="18" height="13" rx="2" /><path d="M8 21h8" />
                <Show when={quiet()}><path d="M8 9l8 5m0-5l-8 5" /></Show>
              </svg>
              <span>Sound</span>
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
        <Show when={roomErr()}><span role="status">3D room unavailable</span></Show>
        <p class="land-notice"><a href={REPO}>h2r on GitHub</a></p>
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
