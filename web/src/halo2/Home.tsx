// The site's one screen (docs/apps/h2-web/web-play.md): a living room around
// 2002 with an Xbox in it (./room.ts, docs/apps/h2-web/web-room.md). The room's
// things are the menu: a click on the Xbox opens your Halo 2 ISO, on the
// game case or the TV continues with the one you opened last, on the PC
// starts the editor. A disc going in takes the camera to the TV, whose
// dashboard flies to its Audio CD player and shows the install as the
// disc's tracks (installState.ts, docs/apps/h2-web/web-room-install.md); the
// game's own picture then fades in on the glass and grows to fill the window. The editor comes
// up from the PC's monitor, after its BIOS, by a view transition. Back, at any point,
// returns to the room. The same actions are a plain list in the page, for a
// keyboard, a screen reader, and a browser that cannot draw the room.

import { ownedPads } from "../lib/pads";
import { useNavigate } from "@solidjs/router";
import { For, Show, batch, createEffect, createSignal, getOwner, on, onCleanup, onMount, runWithOwner, type Accessor } from "solid-js";
import { WARM_CAP, drawsSmall, feeding, roomCovered, whenReady, type Shown, type Warming } from "./viewSwap";
import { STUDIO_PAGE, roomPath, type RoomAt, type RoomRoot } from "../routes";
import { outOfTheRoom, roomShown, takeAtTv, takeThroughTv } from "../RoomDoor";
import { keepMenu, keptMenu, menuFor, menuWords } from "../dash/menu";
import { prepareXdash, releaseXdash } from "../dash/xdashReady";
import { identity } from "../state/identity";
import type { Room, ScreenRect } from "./room";
import { IDLE_SECONDS, inRoom, leaveBy, phaseOf, viewSeat, wheelStep, type Phase, type Seat } from "./roomState";
import { BACK_KEYS, listNav } from "./nav";
import { headOf, identifyIso, open, type Opened, type Progress } from "./disc";
import { HEAD_LEN, sortFolder, type Found } from "./discFolder";
import { pick } from "./files";
import { droppedFiles, gameFolder, hasFolderPaths, missingFromFolder } from "./gameFolder";
import { browserDisc, plainFolder, placeAction, PLACE_OPTIONS, type DiscChoice } from "./browserDisc";
import { canBoot, check } from "./report";
import { roomLaunch } from "./liftedRun";
import { LiftedGame, type GameStage, type InstallReport } from "./LiftedGame";
import { createInstall, detailOf, stepOf, stepsOf, type ImportStep, type InstallSnapshot, type InstallStepKey } from "./installState";
import { mountMessageDialog } from "../dash/messageDialog";
import type { MessageButton } from "../xdash/message";
import { LEVEL_MOVE } from "../xdash/level";
import { Report } from "./DiscReport";
import { ForgeShelf } from "./ForgeShelf";
import { BIOS_SECONDS } from "./bios";
import { canRemember, forgetExtra, lastExtras, discardLegacyScore, mark, pickExtra, reopenExtra, type PlaceMode } from "./remember";
import { EXTRA_INFO, EXTRA_KINDS, addDisc, addedDiscs, extraImage, onDiscs, removeDisc, setFolders, type ExtraKind } from "./extraDiscs";
import { type Marked, FINE_SECONDS, abandoned, broke, brokeText, fine, lastFailure, mayStartByItself, shortReason, started, type DiscId } from "./bootMark";
import { INTRO, NO_INTRO, canSkip, introDone, introHolds, introStart, introStep, introStopped, tvShows, type IntroEvent } from "./introState";
import { playIntro, type IntroPlayer } from "./intro";
import { failureHead, failureLeaves, introWanted, launches } from "./bootFlow";
import { VIEW_KEYS, deviceOf, firstDevice, playStation, prompt, viewButtons, type Device } from "./pageInput";
import { HINT, createPlaceHint, hintText, type Place } from "./placeHint";

/** One action in the page's list; `hint` describes it to a screen reader. */
type Item = { label: string; hint: string; disabled?: boolean; go: () => void };

const REPO = "https://github.com/0xdeafcafe/h2r";
/** The room has opened once in this page: a later visit (back from the
 * site's dashboard) finds the console on, while a page load, a refresh
 * included, boots it with its animation, whatever menu the tab remembers. */
let roomOpened = false;
/** Seconds at most the camera takes into the TV's glass before the site
 * takes over; it takes over as soon as the glass covers the window, in
 * about room.ts's INTO.glide. */
const TV_GLIDE = 2;
/** Seconds after a disc goes in from the room's own view before the TV's
 * dashboard flies to the CD player: the camera's glide to the TV, about
 * so the flight starts as the camera settles and is seen from the TV: the
 * glide is about 95% there at 2.2 s, so 0.9 s played most of the flight
 * mid-glide [by-eye, the owner's pick]. */
const FOCUS_GLIDE = 1.6;
/** Seconds the install shows on the TV's CD player before the game may
 * launch, so a disc whose game is cached (its boot in under a second) is
 * still seen going in and copying before the launcher's black and the
 * intro [by-eye]. */
const CD_HOLD = 1.5;
/** Seconds a wheel turn that stepped the camera (into or out of the glass,
 * or Back) holds the wheel: the rest of the same turn does nothing [by-eye]. */
const WHEEL_HOLD = 0.7;
/** The plaque's link: the tool of the trade. */
const LAGSWITCH = "https://en.wikipedia.org/wiki/Cain_and_Abel_(software)";
/** The poster's link. */
const IN_THE_END = "https://en.wikipedia.org/wiki/In_the_End";
/** A link out of the page, in a new tab. */
const visit = (href: string) => { window.open(href, "_blank", "noopener"); };
/** In development, `?room=title|reading|disc|boot|editor` shows the room in
 * that phase with a stand-in disc; `?room=ask` a remembered disc waiting on
 * the browser's permission; `?room=launch` the launch, the TV gone black;
 * `?room=quit` the launch with the camera inside the glass, then, DEMO_QUIT
 * seconds after the room is ready, the quit Halo 2's sign-out makes (`quit`);
 * `?room=broke` a remembered disc whose last boot broke. */
const DEMO = import.meta.env.DEV ? (new URLSearchParams(location.search).get("room") as Phase | "ask" | "launch" | "quit" | "broke" | null) : null;
/** Seconds `?room=quit` holds the launch before it quits. */
const DEMO_QUIT = 8;

/** TellUser's first line for a failed install, by the step that failed
 * (boot-design-2 design.md, "Errors"); the second is the report's first
 * problem or the error's own words. */
const FAILED = { read: failureHead("read", false) } as const;
/** TellUser's last line when the remembered disc's boot broke (bootMark.ts). */
const NOT_BY_ITSELF = "It won't start by itself next time.";

/** The title the CD player shows before the disc's own is read [by-eye]. */
const DISC_TITLE = "Halo 2";

/** Seconds the page's picture takes to fade in on the glass, to settle into
 * the window once full (liftedGame.css, `.land-game`), and at most for the
 * camera to go into the glass (room.ts, `into`) before the picture takes the window anyway. */
const ARRIVE = { fade: 1.1, grow: 0.9, into: 3 } as const;

/** Where in the room the address is (Page.tsx, `roomOf`): the room, or the game on its TV. */
export interface Where { root: RoomRoot; at: RoomAt }

export function Home(props: { where: Accessor<Where> }) {
  const navigate = useNavigate();
  const launch = roomLaunch(location.search);
  /** The game's address was added by `play` this visit, so Back can take it off. */
  let pushed = false;
  /** Come in from the dashboard: the camera starts inside the TV (RoomDoor.tsx). */
  const fromTv = takeThroughTv();
  /** Back out of the dashboard: the camera stops on the TV, which is driven, as when it went in. */
  const atTv = takeAtTv();
  /** The dashboard's Games screen sent the visitor here to play the
   * remembered disc: through the TV to the game's address, so the camera
   * stays inside the glass (the owner's answer 4, boot-design-2). */
  const fromGames = fromTv && props.where().at === "play";
  let canvas!: HTMLCanvasElement;
  let main!: HTMLElement;
  /** The box over the TV's glass that holds the page's buttons for its messages. */
  let tvHost!: HTMLDivElement;
  let collectionInput!: HTMLInputElement;
  let isoInput!: HTMLInputElement;
  let dirInput!: HTMLInputElement;
  const [room, setRoom] = createSignal<Room>();
  const [roomReady, setRoomReady] = createSignal(false);
  const [roomErr, setRoomErr] = createSignal(false);
  const [quiet, setQuiet] = createSignal(false);
  const [lampOn, setLampOn] = createSignal(true);
  // The page opens idle: the room comes on by itself, and the first key or click wakes the menu.
  const [idle, setIdle] = createSignal((!DEMO || DEMO === "title") && !atTv);
  const [opened, setOpened] = createSignal<Opened | null>(null);
  /** Opened at the game's address, its disc not yet back in (or asked for):
   * the phase is the disc's already, so the room starts with the camera at
   * the TV instead of in the room's own view and then gliding there. */
  const [coming, setComing] = createSignal(props.where().at === "play");
  const [report, setReport] = createSignal(false);
  const [lifted, setLifted] = createSignal(false);
  const [editor, setEditor] = createSignal(DEMO === "editor");
  const [busy, setBusy] = createSignal<string | null>(null);
  const [prog, setProg] = createSignal<Progress | null>(null);
  /** The install's failure: the step, and the words TellUser shows on the
   * TV over the CD player. The step stays lit until Back. */
  /** A notice that is not a failure (LiftedGame's `onNote`: no WebGPU), shown on the hint line. */
  const [note, setNote] = createSignal("");
  const [failure, setFailure] = createSignal<{ step: InstallStepKey; text: string } | null>(null);
  /** A remembered disc waiting on the browser's permission: AskQuestion on
   * the TV over the CD player at 0%, its YES the gesture `reopen` needs. */
  const [waiting, setWaiting] = createSignal<DiscChoice | null>(null, { equals: false });
  /** Where the camera is while the game comes up (the view in force): at
   * the TV, inside its glass, or back on the couch (` or the touchpad). */
  const [seat, setSeat] = createSignal<Seat>(fromGames ? "glass" : "tv");
  /** The close view the couch steps back to: the TV or its glass. */
  let closeSeat: "tv" | "glass" = fromGames ? "glass" : "tv";
  /** The camera has come to the TV: its dashboard may fly to the CD player (FOCUS_GLIDE). */
  const [focused, setFocused] = createSignal(false);
  /** The TV's dashboard has flown to the CD player: its messages may show
   * (a message holds the replica's level change, so it waits for the flight). */
  const [onCd, setOnCd] = createSignal(false);
  const [drag, setDrag] = createSignal(false);
  const discs = browserDisc();
  const storage = discs.storage;
  const [discStorage, setDiscStorage] = createSignal(storage.view());
  const [discSettings, setDiscSettings] = createSignal(false);
  const [changingPlace, setChangingPlace] = createSignal(false);
  const showStorage = () => setDiscStorage(storage.view());
  const refreshStorage = () => storage.refresh().then(showStorage);
  const [choice, setChoice] = createSignal<DiscChoice | null>(null);
  const kept = () => choice()?.record ?? null;
  const placeControls = () => placeAction(choice());
  let discTurn = 0;
  /** How far the game has come up (LiftedGame's stages). */
  const [stage, setStage] = createSignal<GameStage | null>(null);
  // How far the game's download and build have got (LiftedGame's `onInstall`).
  const [fetched, setFetched] = createSignal<InstallSnapshot["download"]>(null);
  const [built, setBuilt] = createSignal<InstallSnapshot["build"]>(null);
  /** The other games' imports before the boot, in order (installState.ts, `ImportStep`). */
  const [imports, setImports] = createSignal<ImportStep[]>([]);
  /** Where the PC's glass is in the window as the page leaves for the editor. */
  const [monitor, setMonitor] = createSignal<(ScreenRect & { picture: string }) | null>(null);
  /** Where the game's or the editor's picture is: not shown, laid on the
   * glass as the camera goes in, filling the window, or on the tube itself
   * with the camera on the couch (`couch`) or gliding from there into the
   * glass (`glide`). */
  const [shown, setShown] = createSignal<Shown>("off");
  /** The view being made ready before a swap (viewSwap.ts): the tube before
   * the game leaves the window, the window once the glide covers it. */
  const [warming, setWarming] = createSignal<Warming>(null);
  /** The swap waiting on the next view's first frame. */
  let warm: { ready(): void } | null = null;
  /** The game's picture is the tube's (the couch view, or the glide from it). */
  const onTube = () => shown() === "tv" || shown() === "couch" || shown() === "glide";
  /** Where the visitor is while the game's picture is up (placeHint.ts). */
  const place = (): Place => (shown() === "tv" ? "tv" : shown() === "couch" ? "couch" : "game");
  /** The hint on how to change place: once, then again only if the visitor seems stuck. */
  const placeHint = createPlaceHint(typeof localStorage === "undefined" ? null : localStorage);
  const [hintOn, setHintOn] = createSignal(false);
  let hintTurn = 0, hintShown = false;
  function showHint() {
    const turn = ++hintTurn;
    setHintOn(true);
    later(HINT.show, () => { if (turn === hintTurn) setHintOn(false); });
  }
  /** The visitor changed place: the hint is learned, and goes. */
  function noteSwitch() { placeHint.switched(); hintTurn++; setHintOn(false); }
  /** An input that did nothing while the game's picture is up. */
  function noteNothing() { if (shown() !== "off" && placeHint.nothing(performance.now() / 1000)) showHint(); }
  // The first time the game takes the window, the hint, unless already learned.
  createEffect(on(shown, (s) => { if (s === "full" && !hintShown && placeHint.wanted) { hintShown = true; showHint(); } }));
  /** A PlayStation pad is in: the hint names its touchpad. */
  const [ps, setPs] = createSignal(false);
  /** The game's way to capture the mouse (LiftedGame `bind`). */
  let game: { capture(): void } | null = null;
  const [glass, setGlass] = createSignal<ScreenRect | null>(null);
  /** The keys, not the pointer, moved last: the chosen action's words show. */
  /** The input used last, for the prompts' words (pageInput.ts). */
  const [device, setDevice] = createSignal<Device>(firstDevice((q) => matchMedia(q).matches));
  /** The intro movie on the TV while the game comes up (introState.ts). */
  const [intro, setIntro] = createSignal(NO_INTRO);
  let player: IntroPlayer | null = null;
  const timers: ReturnType<typeof setTimeout>[] = [];
  const later = (seconds: number, f: () => void) => { timers.push(setTimeout(f, seconds * 1000)); };

  /** When a key, a click, a pad or the pointer last touched the page (the idle clock). */
  let lastTouch = performance.now();
  let gone = false;
  onMount(() => {
    const owner = getOwner();
    onCleanup(discs.onChange(() => { void refreshStorage(); }));
    const refreshVisible = () => { void refreshStorage(); };
    addEventListener("pageshow", refreshVisible);
    onCleanup(() => removeEventListener("pageshow", refreshVisible));
    void refreshStorage();
    if (DEMO === "ask") void import("./roomDemo").then(({ demoRemembered }) => setWaiting({ source: "handle", record: demoRemembered(), files: null }));
    if (DEMO === "reading") { setBusy("Reading the disc image"); setProg({ step: "maps", done: 5, total: 13, current: "coagulation.map" }); }
    if (DEMO === "disc" || DEMO === "boot" || DEMO === "launch" || DEMO === "quit") void import("./roomDemo").then(({ demoDisc }) => { setOpened(demoDisc()); if (DEMO === "boot") { setStage("lift"); setFetched({ done: 31_000_000, total: 31_000_000 }); setBuilt("analyse"); } if (DEMO === "launch" || DEMO === "quit") { setStage("run"); setFetched("cached"); setBuilt("cached"); } if (DEMO === "quit") stepSeat("glass"); });
    if (DEMO === "broke") void import("./roomDemo").then(({ demoBroken }) => setChoice({ source: "handle", record: demoBroken(), files: null }));
    else if (props.where().at === "room") void findChoice();
    // The other discs an earlier visit remembered: back in where the browser
    // already allows it; the rest wait for a click (`resume`).
    void restoreExtras(false);
    onCleanup(onDiscs(() => setExtras(addedDiscs())));
    void discardLegacyScore();
    if (props.where().at === "play") atGamePath();
    import("./room")
      .then(({ startRoom }) => {
        if (gone) return;
        const started = startRoom(canvas, main, {
          loaded: roomShown,
          menuPick: pickBar,
          ready: () => {
            setRoomReady(true);
            if (DEMO === "quit") later(DEMO_QUIT, quit);
            // The site's menu made ahead, so the TV's glass hands over to it without a stall.
            later(2, () => { if (!gone) prepareXdash(menuWords(!!identity.me())); });
          },
          failed: () => { setRoomErr(true); setRoomReady(false); roomShown(); },
          act: (act) => {
            if (busy()) return;
            if (act === "open") void choose("iso-file");
            else if (act === "continue") { const r = choice(); if (r) fromTheCase(r); }
            else if (act === "dashboard") { if (tvOn) drive(true); }
            else if (act === "tvpower") { tvOn = !tvOn; started.power(tvOn); }
            else if (act === "mute") { started.sound.mute(!quiet()); setQuiet(!quiet()); }
            else if (act === "editor") startEditor();
            else if (act === "lamp") setLampOn(!lampOn());
            else if (act === "github") visit(REPO);
            else if (act === "lagswitch") visit(LAGSWITCH);
            else if (act === "poster") visit(IN_THE_END);
          },
        }, fromTv ? "tv" : roomOpened && keptMenu() ? "on" : undefined);
        roomOpened = true;
        setQuiet(started.sound.muted);
        // The TV shows the site's main menu as the site has it: its items, and the one left selected.
        runWithOwner(owner, () => createEffect(() => {
          const signedIn = !!identity.me();
          started.menu(menuWords(signedIn, true), Math.max(0, menuFor(signedIn).indexOf(keptMenu() ?? menuFor(signedIn)[0]!)), menuWords(signedIn));
        }));
        setRoom(started);
        // From the Games screen: the camera stays inside the glass, and the
        // TV's replica starts on the Games screen the site left.
        if (fromGames) { started.into("tv"); started.tvStartsOn("games"); }
        // The TV's messages (TellUser, AskQuestion) have the page's own
        // buttons over them (messageDialog.ts), in a box laid on the glass
        // each frame one shows, so a click or Enter on YES is the page's.
        const dialog = mountMessageDialog({
          host: tvHost,
          x: started.tv,
          clock: () => started.tv.clock(),
          cue: (c) => { if (c !== "complete") started.sound.cue(c); },
          answered,
        });
        let placeRaf = 0;
        const place = () => {
          placeRaf = requestAnimationFrame(place);
          const g = started.tv.message.kind === null ? null : started.screenRect("tv");
          if (!g) return;
          Object.assign(tvHost.style, { left: `${g.left}px`, top: `${g.top}px`, width: `${g.width}px`, height: `${g.height}px` });
          dialog.layout();
        };
        placeRaf = requestAnimationFrame(place);
        runWithOwner(owner, () => onCleanup(() => { cancelAnimationFrame(placeRaf); dialog.dispose(); }));
        // Back out of the dashboard: the camera pulls out of the glass to the TV, driven, as it was gone into.
        if (atTv) drive(true);
        if (import.meta.env.DEV) (window as unknown as { h2rRoom?: Room }).h2rRoom = started;
      })
      .catch(() => setRoomErr(true));

    // Left alone a while, the room sits back and asks for start. A key, a
    // click, a pad or the wheel turned in wakes it; the pointer only moving
    // doesn't, so it can wander the room from the sofa. Escape, or the wheel
    // turned out, sits back again.
    const touch = () => { lastTouch = performance.now(); if (idle()) setIdle(false); };
    const sitBack = () => {
      if (driving()) { leaveTv(); return; }
      if (!idle() && inRoom(phase()) && performance.now() - Math.max(leftTv, backAt) > 500) setIdle(true);
    };
    // Escape sits back only when this page saw it go down: the Escape (or
    // B) that left the dashboard comes up here, and must not.
    const down = new Set<string>();
    const keyDown = (e: KeyboardEvent) => { down.add(e.code); };
    const keyTouch = (e: KeyboardEvent) => {
      setDevice("keys");
      const seen = down.delete(e.code);
      if (shown() !== "off" && BACK_KEYS.includes(e.key)) noteNothing();
      if (e.key !== "Escape") touch();
      else if (seen && !introHolds(intro()) && !(e.target instanceof HTMLInputElement)) sitBack();
    };
    const pointerTouch = (e: PointerEvent) => { touch(); setDevice(deviceOf(e)); };
    const pointerMove = (e: PointerEvent) => { lastTouch = performance.now(); setDevice(deviceOf(e)); };
    // While the game comes up the wheel steps the camera: out of the glass
    // to the TV, then (at the TV) Back to the room; in, from the TV into the
    // glass. One step a turn (WHEEL_HOLD).
    let wheelHeld = -Infinity;
    const wheel = (e: WheelEvent) => {
      const now = performance.now();
      if (now - wheelHeld < WHEEL_HOLD * 1000) { wheelHeld = now; return; }
      if (e.deltaY === 0) return;
      if (watchWheel(e.deltaY > 0)) { wheelHeld = now; return; }
      if (shown() === "tv" || shown() === "couch") { noteNothing(); return; }
      const step = wheelStep({ installing: installing(), seat: seat(), mayGoBack: mayGoBack(), asking: asking() }, e.deltaY > 0);
      if (step === "sit") sitBack();
      else if (step === "wake") touch();
      else {
        wheelHeld = now;
        if (step === "back") goBack(); else stepSeat(step);
      }
    };
    addEventListener("keydown", keyDown);
    addEventListener("keyup", keyTouch);
    addEventListener("pointermove", pointerMove);
    addEventListener("pointerdown", pointerTouch);
    addEventListener("wheel", wheel, { passive: true });
    const watch = setInterval(() => {
      const pads = ownedPads();
      if (pads.some((p) => p?.buttons.some((b) => b.pressed))) { touch(); setDevice("pad"); }
      if (!idle() && inRoom(phase()) && performance.now() - lastTouch > IDLE_SECONDS * 1000) setIdle(true);
      if (!inRoom(phase())) setClock(performance.now() / 1000);
    }, 500);
    // Away from the couch, until Halo 2 is running, the ways back are the
    // natural ones, with no button for it: Escape, Backspace or b, a pad's B,
    // or the wheel turned out (`mayGoBack`). While the intro holds the TV
    // the menu's keys are paused: Enter and Space skip it (once they may);
    // a click or tap off the page's buttons skips; on a pad, A or Start skips.
    const introKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement) return;
      const holds = introHolds(intro());
      if (holds && (e.key === "Enter" || e.key === " ")) skip();
      else if (mayGoBack() && BACK_KEYS.includes(e.key)) goBack();
      else return;
      e.preventDefault();
    };
    // A failure off the TV (its OK answered or never shown): a click or tap goes Back, as Escape does.
    const introPoint = (e: PointerEvent) => {
      if (e.target instanceof Element && e.target.closest("button, a")) return;
      if (introHolds(intro())) skip();
      else if (failureLeaves({ failed: !!failure(), asking: asking(), inRoom: inRoom(phase()) })) goBack();
    };
    let padHeld = { go: true, back: true }, padRaf = 0;
    let askHeld = [true, true, true, true];
    const introPad = () => {
      padRaf = requestAnimationFrame(introPad);
      // A message on the TV takes the pad: A, B, left and right (messageStep).
      if (asking()) {
        const pad = ownedPads().find((p) => p) ?? null;
        const now = [0, 1, 14, 15].map((b) => !!pad?.buttons[b]?.pressed);
        (["select", "back", "left", "right"] as const).forEach((input, i) => { if (now[i] && !askHeld[i]) { setDevice("pad"); tvMessage(input); } });
        askHeld = now;
        padHeld = { go: true, back: true };
        return;
      }
      askHeld = [true, true, true, true];
      const holds = introHolds(intro());
      if (!holds && !mayGoBack()) { padHeld = { go: true, back: true }; return; }
      const pad = ownedPads().find((p) => p) ?? null;
      const go = holds && !!pad && (!!pad.buttons[0]?.pressed || !!pad.buttons[9]?.pressed);
      const away = !!pad?.buttons[1]?.pressed;
      if (go && !padHeld.go) { setDevice("pad"); skip(); }
      if (away && !padHeld.back && mayGoBack()) goBack();
      padHeld = { go, back: away };
    };
    padRaf = requestAnimationFrame(introPad);
    // While the game plays, ` (the key left of 1), the pad's Xbox or PS
    // button, or the touchpad's click (a PlayStation pad) step out of the
    // game to watch it on the TV and back in (pageInput.ts, VIEW_KEYS and
    // viewButtons). Neither is a control of the
    // game's; LiftedGame passes the key to it no more. First, in
    // the capture phase, so no other key handler of the page sees them.
    const playing = () => (lifted() && !!opened()) || installing();
    const viewKey = (e: KeyboardEvent) => {
      if (!playing() || !VIEW_KEYS.includes(e.code) || e.target instanceof HTMLInputElement) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.type === "keydown" && !e.repeat) switchView();
    };
    let viewHeld: boolean[] = [], viewRaf = 0;
    const viewPad = () => {
      viewRaf = requestAnimationFrame(viewPad);
      const pads = ownedPads();
      const now = pads.map((p) => !!p && viewButtons(p).some((b) => !!p.buttons[b]?.pressed));
      if (playing() && now.some((down, i) => down && !viewHeld[i])) { setDevice("pad"); setPs(pads.some((p) => !!p && playStation(p.id))); switchView(); }
      viewHeld = now;
    };
    viewRaf = requestAnimationFrame(viewPad);
    // From the couch a click on the room captures the mouse for the game, as a click on its canvas does full screen.
    const couchPoint = (e: PointerEvent) => {
      if (onTube() && !(e.target instanceof Element && e.target.closest("button, a"))) game?.capture();
    };
    addEventListener("keydown", viewKey, true);
    addEventListener("keyup", viewKey, true);
    main.addEventListener("pointerdown", couchPoint);
    onCleanup(() => {
      removeEventListener("keydown", viewKey, true);
      removeEventListener("keyup", viewKey, true);
      main.removeEventListener("pointerdown", couchPoint);
      cancelAnimationFrame(viewRaf);
    });
    addEventListener("keydown", introKey);
    main.addEventListener("pointerdown", introPoint);
    // Back from the editor, the page comes back as it was left: at the PC. Sit back in the room.
    const shownAgain = (e: PageTransitionEvent) => { if (e.persisted && editor()) later(1, back); };
    addEventListener("pageshow", shownAgain);
    onCleanup(() => {
      removeEventListener("pageshow", shownAgain);
      removeEventListener("keydown", introKey);
      main.removeEventListener("pointerdown", introPoint);
      cancelAnimationFrame(padRaf);
      removeEventListener("keydown", keyDown);
      removeEventListener("keyup", keyTouch);
      removeEventListener("pointermove", pointerMove);
      removeEventListener("wheel", wheel);
      removeEventListener("pointerdown", pointerTouch);
      clearInterval(watch);
    });
  });
  onCleanup(() => { gone = true; storage.cancel(); discs.close(); timers.forEach(clearTimeout); player?.stop(); room()?.stop(); releaseXdash(); });
  // Out of sight, the room does nothing; it draws a fresh frame as it is uncovered (room.ts, `cover`).
  createEffect(() => room()?.cover(roomCovered(shown(), report())));
  // The game gone, the dashboard has the tube back. Full screen keeps the
  // game's last frame on it, under the canvas fading in over the glass.
  createEffect(() => { if (shown() === "off") room()?.feed(null); });
  createEffect(() => room()?.sound.hush(shown() !== "off"));
  createEffect(() => room()?.lamp(lampOn()));
  const live = () => roomReady() && !roomErr();

  /** The other discs added (extraDiscs.ts), for the list. */
  const [extras, setExtras] = createSignal(addedDiscs());

  /** The other discs an earlier visit remembered, back in. `ask` (from a click)
   * may ask the browser's permission for each. */
  async function restoreExtras(ask: boolean) {
    for (const r of await lastExtras()) {
      if (addedDiscs()[r.kind]) continue;
      const f = await reopenExtra(r, ask).catch(() => null);
      if (f) addDisc(r.kind, f);
    }
  }

  const extraInputs: Partial<Record<ExtraKind, HTMLInputElement>> = {};
  /** The files a plain input gave for one of the other discs. */
  function takeExtra(kind: ExtraKind, files: File[]) {
    const got = extraImage(files);
    if (files.length && !got.ok) fail("read", got.why);
    else if (got.ok) addDisc(kind, got.file as File);
  }

  /** Add (or take out) one of the other discs, beside Halo 2's. */
  async function toggleExtra(kind: ExtraKind) {
    if (addedDiscs()[kind]) {
      removeDisc(kind);
      void forgetExtra(kind);
      return;
    }
    try {
      if (canRemember()) addDisc(kind, await pickExtra(kind));
      else {
        // The page's own hidden input for this disc (below): a boot check
        // hands it a file directly (web/scripts/halo2/game-boot.mjs, --extra).
        extraInputs[kind]?.click();
        return;
      }
    } catch (e) {
      if ((e as Error).name !== "AbortError") fail("read", (e as Error).message);
    }
  }

  /** A folder's other things, offered before Halo 2 boots (discFolder.ts):
   * each one picked or skipped, and what boots once answered. */
  type Offer = { found: Found<File>[]; picked: Set<string>; boots: File[]; what: string; of: DiscId | null; note: string };
  const [offer, setOffer] = createSignal<Offer | null>(null, { equals: false });
  /** What the remembered folder's last boot took from it, by path; null when never asked. */
  const PICKS_KEY = (of: DiscId) => `h2r-folder-picks:${of.name}`;
  function keptPicks(of: DiscId): string[] | null {
    try {
      const v = localStorage.getItem(PICKS_KEY(of));
      return v === null ? null : (JSON.parse(v) as string[]);
    } catch { return null; }
  }
  function keepPicks(of: DiscId, paths: string[]) {
    try { localStorage.setItem(PICKS_KEY(of), JSON.stringify(paths)); } catch { /* Storage unavailable: asked again next time. */ }
  }
  /** The folder's things taken beside Halo 2 for this visit. */
  function takeFound(found: readonly Found<File>[]) {
    for (const x of found) if (x.kind === "mappack" || x.kind === "halo1" || x.kind === "halo3") addDisc(x.kind, x.files[0]!);
    setFolders(found.filter((x) => x.kind === "h1maps").map((x) => ({ kind: "h1maps" as const, path: x.path, files: x.files })));
  }
  /** The offer answered: the picked things in, then Halo 2 up. */
  function answerOffer(all: boolean) {
    const o = offer();
    if (!o) return;
    setOffer(null);
    const taken = all ? o.found.filter((x) => !x.why && o.picked.has(x.path)) : [];
    if (o.of) keepPicks(o.of, taken.map((x) => x.path));
    takeFound(taken);
    void take(o.boots, o.what, o.of, true, o.note);
  }
  function offerItems(o: Offer): Item[] {
    const n = o.found.filter((x) => !x.why && o.picked.has(x.path)).length;
    return [
      ...o.found.map((x): Item => x.why
        ? { label: `– ${x.label}`, hint: `Not imported: ${x.why}`, disabled: true, go: () => {} }
        : {
          label: `${o.picked.has(x.path) ? "✓" : "○"} ${x.label}${x.levels ? `: ${x.levels} levels` : ""}`,
          hint: o.picked.has(x.path) ? "Imported before Halo 2 starts; select to skip it this time" : "Skipped; select to import it",
          go: () => { if (!o.picked.delete(x.path)) o.picked.add(x.path); setOffer(o); },
        }),
      { label: n ? `Import ${n} and play` : "Play", hint: "Each import is a step on the CD player, map by map; the next visit keeps what it made", go: () => answerOffer(true) },
      { label: "Play Halo 2 only", hint: "Skip all of them this time", go: () => answerOffer(false) },
      { label: "Back", hint: "Take the folder out", go: () => setOffer(null) },
    ];
  }

  /** A read started for a visit that has since gone Back: its disc is dropped. */
  let readId = 0;
  /** `files` in, then the game up. `of` is the remembered disc they are,
   * whose record keeps how the boot went (bootMark.ts); null for a disc
   * dropped or opened with the plain input. */
  async function take(files: File[], what: string, of: DiscId | null = null, sorted = false, folderNote = "") {
    if (!files.length || busy()) return;
    const turn = ++discTurn;
    // A folder: sorted first (discFolder.ts). Halo 2 boots; what else it
    // holds is offered, or, for the remembered folder, what was taken before.
    if (!sorted && hasFolderPaths(files)) {
      setBusy("Looking through the folder");
      setFailure(null);
      let s;
      let folder;
      try {
        folder = gameFolder(files);
        s = await sortFolder(folder.files, identifyIso, (f) => headOf(f, HEAD_LEN));
      } catch (e) {
        setBusy(null);
        fail("read", (e as Error).message);
        return;
      } finally {
        setBusy(null);
      }
      if (turn !== discTurn || gone) return;
      const h2 = s?.halo2;
      if (h2?.kind !== "iso" && (!folder.image || folder.missing.length)) {
        fail("read", missingFromFolder(folder.missing) || "That folder has no Halo 2 disc image or game files.");
        return;
      }
      const boots = h2?.kind === "iso" ? [h2.image] : [folder.image!];
      if (h2?.kind !== "iso") folderNote = folder.note;
      const rest = s?.found ?? [];
      const before = of ? keptPicks(of) : null;
      if (before) {
        takeFound(rest.filter((x) => !x.why && before.includes(x.path)));
      } else if (rest.length) {
        setOffer({ found: rest, picked: new Set(rest.filter((x) => !x.why).map((x) => x.path)), boots, what, of, note: folderNote });
        nav.setSel(0);
        return;
      }
      files = boots;
    }
    const id = ++readId;
    setIdle(false);
    setFailure(null);
    setNote(folderNote);
    installView.reset();
    setBusy(what);
    setProg(null);
    boot = of ? { disc: of, settled: false } : null;
    // Its last boot broke ("Try … anyway"): this one has no launch show (bootFlow.ts).
    setRetry(!!of && !!lastFailure(kept()));
    if (of) markKept(of, (r) => started(r, of, Date.now()));
    /** The read failed: for the remembered disc, a boot that broke. */
    const readFailed = (why: string) => {
      bootBroke(why || FAILED.read);
      fail("read", of ? `${why}\n${NOT_BY_ITSELF}`.trim() : why);
    };
    try {
      const disc = await open(files, setProg);
      if (id !== readId) return;
      setOpened(folderNote ? { ...disc, intro: null } : disc);
      const source = pick(files);
      storage.offer(source.kind === "iso" ? source.image : null, choice()?.source === "copy" && of === choice()?.record);
      showStorage();
      if (canBoot(disc.report)) play();
      else readFailed(warnings()[0]?.text ?? "");
    } catch (e) {
      if (id === readId) readFailed((e as Error).message);
    } finally {
      if (id === readId) { setBusy(null); setProg(null); }
    }
  }

  async function choose(mode: PlaceMode) {
    const turn = ++discTurn;
    if (!canRemember()) {
      (mode === "iso-file" ? isoInput : dirInput).click();
      return;
    }
    try {
      const selected = await discs.pick(mode);
      if (!selected || turn !== discTurn || gone) return;
      setChangingPlace(false);
      if (mode !== "iso-file") {
        try { localStorage.removeItem(PICKS_KEY(selected.record)); } catch { /* Storage unavailable. */ }
      }
      if (lifted() && opened()) leave();
      await takeChoice(selected);
    } catch (error) {
      if ((error as Error).name !== "AbortError") fail("read", (error as Error).message);
    }
  }

  function fromTheCase(r: DiscChoice) {
    if (!busy()) void resume(r);
  }

  async function takeChoice(selected: DiscChoice) {
    setChoice(selected);
    if (!selected.files) { setIdle(false); return; }
    const { record } = selected;
    const folder = selected.source === "handle" || selected.source === "folder" ? selected.folder : undefined;
    const id = selected.source === "handle" ? selected.identity ?? record : selected.source === "folder" ? null : record;
    if (folder && (!folder.image || folder.missing.length)) {
      fail("read", missingFromFolder(folder.missing) || "That folder has no Halo 2 game files.");
      return;
    }
    const files = folder?.image ? [folder.image] : selected.files;
    await take(files, `Reading ${record.name}`, id, !!folder, folder?.note);
  }

  async function resume(r: DiscChoice, path?: string) {
    const turn = ++discTurn;
    const selected = await discs.load(r, path);
    if (turn !== discTurn || gone) return;
    setWaiting(null);
    if (!selected) { setChoice(null); return; }
    if (selected.files) await restoreExtras(true).catch(() => {});
    if (turn === discTurn && !gone) await takeChoice(selected);
  }

  async function takePlainFolder(files: File[], turn = ++discTurn) {
    if (!files.length) return;
    try {
      const selected = await plainFolder(files);
      if (turn === discTurn && !gone) await takeChoice(selected);
    } catch (error) {
      if (turn === discTurn && !gone) fail("read", (error as Error).message);
    }
  }

  async function forgetPlace() {
    try {
      await discs.forget();
      if (choice()?.source === "handle") setChoice(null);
      setChangingPlace(false);
    } catch (error) {
      setNote((error as Error).message);
    }
  }

  /** This boot is a retry of the remembered disc whose last boot broke:
   * no intro and no launcher's black before the game's picture (bootFlow.ts). */
  const [retry, setRetry] = createSignal(false);
  /** The boot of the remembered disc under way: which disc, and whether it
   * has come up fine or broken yet (`take`, `bootFine`, `bootBroke`). */
  let boot: { disc: DiscId; settled: boolean } | null = null;
  /** The remembered disc's marks, in order: each changes the record in the
   * page at once and then in IndexedDB. */
  let marks: Promise<unknown> = Promise.resolve();
  function markKept(id: DiscId, change: (r: Marked) => Marked) {
    setChoice((selected) => {
      if (!selected) return selected;
      const identity = selected.source === "handle" ? selected.identity ?? selected.record : selected.record;
      const boot = change({ ...identity, boot: selected.record.boot }).boot;
      return { ...selected, record: { ...selected.record, boot } } as DiscChoice;
    });
    marks = marks.then(() => mark(id, change));
  }
  /** The remembered disc's boot broke, before its picture or after: it
   * won't start by itself again until a boot comes up fine. */
  function bootBroke(why: string) {
    const b = boot;
    if (!b) return;
    b.settled = true;
    markKept(b.disc, (r) => broke(r, b.disc, shortReason(why), Date.now()));
  }
  /** The remembered disc's boot came up fine (FINE_SECONDS past its first
   * picture, or a quit to the dashboard): its mark goes. */
  function bootFine() {
    const b = boot;
    if (!b || b.settled) return;
    b.settled = true;
    markKept(b.disc, (r) => fine(r, b.disc));
  }
  /** The game gone before a verdict (Back): the boot leaves no mark of its own. */
  function bootLeft() {
    const b = boot;
    boot = null;
    if (b && !b.settled) markKept(b.disc, (r) => abandoned(r, b.disc));
  }

  /** The permission's words on the TV (boot-design-2, "The permission");
   * a pad's A is no gesture to the browser, so after a pad they say which
   * key or click is (open question 6's recommendation). */
  const askText = (r: DiscChoice) =>
    `Halo 2 plays from ${r.record.name} on this computer.\n\nLet the browser read it again?${device() === "pad" ? "\nPress Enter or click YES." : ""}`;

  /** An answer on the TV's message: YES to the permission reopens the disc
   * (inside the click or the key, so the browser takes it as the gesture);
   * NO goes back, as B does; OK closes a failure. */
  function answered(a: MessageButton) {
    const w = waiting();
    if (a === "yes" && w) void resume(w);
    // NO goes back, as B does: a player left at 0% with nothing to answer
    // was a dead end. Starting the disc again asks again.
    else if (a === "no" && w) goBack();
    // OK on a failure: Back to the room, as Escape does, where the menu offers
    // "Try <name> anyway" (bootFlow.ts `failureLeaves`).
    else if (a === "ok" && failure()) goBack();
  }

  async function findChoice() {
    const turn = ++discTurn;
    const result = await discs.resolve();
    if (turn !== discTurn || gone) return undefined;
    setChoice(result);
    return result;
  }

  /** A direct visit or Forward opens a readable disc, unless its boot
   * broke. The room offers a click when it needs permission or a choice. */
  function atGamePath() {
    setComing(true);
    void findChoice().then((result) => {
      if (props.where().at !== "play" || result === undefined) { setComing(false); return; }
      if (result?.files && mayStartByItself(result.record)) {
        void takeChoice(result).finally(() => setComing(false));
        return;
      }
      setComing(false);
      if (result) setIdle(false);
      navigate(roomPath(props.where().root, "room"), { replace: true });
    });
  }

  /** The disc is in and can boot: the game comes up on the TV. The address
   * becomes the game's (`<room>/halo2`), so the browser's Back comes back to the room. */
  function play() {
    // `pushed` first: the address's change runs the effect that tells this push from a Forward.
    if (props.where().at !== "play") { pushed = true; navigate(roomPath(props.where().root, "play")); }
    setStage(null);
    setFetched(null);
    setBuilt(null);
    setImports([]);
    setLifted(true);
    startIntro();
  }

  /** Whether the intro is wanted, as play starts: not without the live
   * room, with reduced motion, or without an intro on the disc. It waits
   * for the boot (`bootIntro`); until then the setup screen shows. */
  function startIntro() {
    const source = opened()?.intro;
    setIntro(introStart(introWanted({ room: !!room() && live(), reducedMotion: matchMedia("(prefers-reduced-motion: reduce)").matches, hasIntro: !!source, retry: retry() })));
  }

  /** The game's code is done and it boots: the intro races INTRO.firstFrame
   * from here. Its first frame in time and it plays on the TV; otherwise the
   * setup screen stays as without it. */
  function bootIntro() {
    const r = room(), source = opened()?.intro;
    if (intro().movie !== "waiting") return;
    if (!r || !source) { send("failed"); return; }
    send("boot");
    player = playIntro(r, source, { first: () => send("frame"), ended: () => send("ended"), failed: () => send("failed") });
    later(INTRO.firstFrame, () => send("late"));
  }

  /** One event for the intro's rules: the player stops when they end the
   * movie, and the game's picture arrives when they let it. */
  function send(e: IntroEvent) {
    const was = intro(), now = introStep(was, e);
    if (now === was) return;
    setIntro(now);
    if (introStopped(now) && player) { player.stop(); player = null; }
    if (introDone(now) && !introDone(was)) arrive("tv");
  }

  /** Enter, Space, a click or a tap, or A or Start on a pad: skip the movie, once loading is at 100%. */
  function skip() {
    if (canSkip(intro())) send("skip");
  }

  /** The glass covers the window: the camera has gone into it. */
  const covers = (g: ScreenRect) => g.left <= 0.5 && g.top <= 0.5 && g.left + g.width >= innerWidth - 0.5 && g.top + g.height >= innerHeight - 0.5;

  /** Run `then` once the camera's glide into a screen has its glass
   * covering the window, or after `cap` seconds anyway, while `still` holds. */
  function whenCovered(which: "tv" | "pc", cap: number, still: () => boolean, then: () => void) {
    let done = false;
    const finish = () => { if (done || !still()) return; done = true; then(); };
    const check = () => {
      if (done || !still()) return;
      const g = room()?.screenRect(which);
      if (!g || covers(g)) finish();
      else requestAnimationFrame(check);
    };
    requestAnimationFrame(check);
    later(cap, finish);
  }

  /** Lay the page's picture on a screen's glass, fade it in, then grow it to
   * fill the window; a game from the case plays on the tube from the couch instead. */
  function arrive(which: "tv" | "pc") {
    if (which === "tv" && seat() === "couch") { toCouch(); return; }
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
      whenCovered(which, ARRIVE.into, () => shown() === "glass", () => setShown("full"));
    });
  }

  /** Watching the game on the TV instead of playing in it: the game's
   * picture on the tube (LiftedGame's `tube`, Room `feed`), the camera at
   * the TV's glass or back on the couch. */
  function toWatch(where: "tv" | "couch") {
    const turn = ++viewTurn;
    watchSeat = where;
    const swap = () => {
      const r = room();
      r?.into(null);
      r?.couch(where === "couch");
      // One flush: the tube's copies stay on, the room draws its first
      // frame with the game's picture fresh on the tube (room.ts, `cover`),
      // and the canvas goes, in the same task.
      batch(() => {
        setWarming(null);
        setGlass(null);
        setShown(where);
      });
    };
    // From the window the tube is made ready first: the game's copies turn
    // on, and the swap waits for the first one (or WARM_CAP), so the tube
    // never shows a picture from the last time it was watched.
    if (shown() !== "full") { swap(); return; }
    setWarming("tube");
    warm = whenReady({ cap: WARM_CAP, later, still: () => turn === viewTurn, then: swap });
  }
  /** Where stepping out of the game goes back to: the TV, or the couch if the visitor went there. */
  let watchSeat: "tv" | "couch" = "tv";
  const toCouch = () => toWatch("couch");

  /** Into the game from watching it: the camera glides into the glass with the
   * game on the tube, and once the glass covers the window the game's own
   * canvas takes it. */
  function toFull() {
    const turn = ++viewTurn;
    const still = () => shown() === "glide" && turn === viewTurn;
    batch(() => {
      setWarming(null);
      setShown("glide");
    });
    const r = room();
    r?.couch(false);
    r?.into("tv");
    // Covered, the game goes back to the window's size while the tube still
    // shows it, and the canvas takes the window once its first frame at
    // that size is drawn (or WARM_CAP).
    whenCovered("tv", ARRIVE.into, still, () => {
      setWarming("full");
      warm = whenReady({
        cap: WARM_CAP,
        later,
        still,
        then: () => batch(() => {
          setWarming(null);
          setShown("full");
        }),
      });
    });
  }
  /** Each switch of the view, so a glide's wait ends with it. */
  let viewTurn = 0;

  /** The view control while the game plays (`, a pad's touchpad click or
   * its Xbox button): out of the game to watch it on the TV, where it was
   * last watched from, and back in. */
  function switchView() {
    const now = shown();
    if (now === "off") { stepSeat(viewSeat(seat(), closeSeat)); return; }
    noteSwitch();
    if (now === "tv" || now === "couch") toFull();
    else toWatch(watchSeat);
  }
  /** The wheel while the game is watched on the TV: out to the couch, in to
   * the TV, and in from the TV back into the game. In the game the wheel is
   * the game's. True when it stepped. */
  function watchWheel(out: boolean): boolean {
    const now = shown();
    if (now !== "tv" && now !== "couch") return false;
    if (out && now === "tv") toWatch("couch");
    else if (!out && now === "couch") toWatch("tv");
    else if (!out && now === "tv") toFull();
    else return false;
    noteSwitch();
    return true;
  }

  /** The install failed at `step`: TellUser on the TV over the CD player,
   * its first line by the step, then `why`. */
  function fail(step: InstallStepKey, why: string) {
    const head = failureHead(step, stage() === "picture");
    setFailure({ step, text: why ? `${head}\n${why}` : head });
  }

  function onInstall(r: InstallReport) {
    if (r.kind === "download") setFetched({ done: r.done, total: r.total });
    else if (r.kind === "import") {
      const { kind: _, ...step } = r;
      setImports((all) => (all.some((x) => x.key === step.key) ? all.map((x) => (x.key === step.key ? step : x)) : [...all, step]));
      if (step.said) setNote(step.said);
    } else setBuilt(r.state);
  }

  /** Where the install has got to (installState.ts). */
  const install = (): InstallSnapshot => ({
    read: prog(),
    opened: !!opened(),
    download: fetched(),
    build: built(),
    imports: imports(),
    start: stage() === "boot" || stage() === "run" ? "boot" : stage() === "picture" ? "picture" : null,
    failed: failure()?.step ?? null,
  });
  /** The install's view on the CD player: its bar held forward, its steps timed. */
  const installView = createInstall(() => opened()?.report.xbe?.title_name || DISC_TITLE);
  /** The clock the steps' times run on, ticked while the install shows. */
  const [clock, setClock] = createSignal(performance.now() / 1000);

  function onStage(next: GameStage) {
    setStage(next);
    if (next === "picture") later(FINE_SECONDS, bootFine);
  }

  /** The game stopped (LiftedGame's `onError`): TellUser on the TV, and for
   * the remembered disc the mark that keeps it from starting by itself. */
  function gameFailed(why: string) {
    const ofKept = !!boot;
    bootBroke(why);
    // Before the game's picture the movie, racing or playing, is cut: the failure shows at once.
    if (stage() !== "picture") send("failed");
    fail(stepsOf(install())[stepOf(install())]!.key, ofKept ? `${why}\n${NOT_BY_ITSELF}` : why);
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
      requestAnimationFrame(() => requestAnimationFrame(() => { location.href = STUDIO_PAGE; }));
    });
  }

  /** Back to the room: through the browser's history when the game added
   * its address this visit (`play`), so the address and the Back button
   * agree; the address leaving the game's brings the room back (`leave`). */
  function back() {
    backAt = performance.now();
    const how = leaveBy(props.where().at === "play", pushed);
    if (how === "here") leave();
    else offPlay(how);
  }
  /** The address off the game's, to the room's; the address's change ends the visit (`leave`). */
  function offPlay(how: "history" | "replace") {
    if (how === "history") history.back();
    else navigate(roomPath(props.where().root, "room"), { replace: true });
  }

  /** Halo 2 signed out and quit from its own main menu (LiftedGame's
   * `onQuit`; the owner's answer 5a, boot-design-2): the game ends as Back
   * ends it (`leave`: the player and its worker stopped, the intro and the
   * install cleared, the remembered disc kept), but the camera stays at the
   * TV, out of the glass if the game filled it, and the TV's dashboard, back
   * on its main menu, is driven, so B goes to the couch (`leaveTv`). The
   * address leaves the game's as `back` has it. */
  function quit() {
    bootFine();
    const how = leaveBy(props.where().at === "play", pushed);
    leave();
    lastTouch = performance.now();
    setIdle(false);
    drive(true);
    if (how !== "here") offPlay(how);
  }
  /** Whether going back is the visitor's to do: the camera away from the
   * couch at the TV (not the TV's dashboard, which has its own B), the game
   * not yet launched. From the launch on (the intro, then the game) the
   * way out is the game's own main menu, and `, the touchpad or the Xbox
   * button steps out to watch it on the TV. */
  const mayGoBack = () => !inRoom(phase()) && !editor() && !driving() && !report() && !asking() && (!launching() || !!failure());
  /** The game is coming up and not yet on the glass or the tube: the camera
   * is the visitor's to step (`seat`). */
  const installing = () => !inRoom(phase()) && phase() !== "editor" && shown() === "off";
  /** Step the camera while the game comes up: to the TV, into its glass, or to the couch. */
  function stepSeat(to: Seat) {
    if (to !== "couch") closeSeat = to;
    setSeat(to);
  }
  // The camera where the visitor has stepped it, while the game comes up.
  createEffect(() => {
    const r = room(), s = seat();
    if (!r || !installing()) return;
    r.couch(s === "couch");
    r.into(s === "glass" ? "tv" : null);
  });
  // A disc going in from the room's own view: the camera glides to the TV
  // first, then its dashboard flies to the CD player; at the TV already
  // (inside the glass, a reload) it flies at once.
  createEffect(on(() => inRoom(phase()) || phase() === "editor", (away, wasAway) => {
    if (away) { setFocused(false); setOnCd(false); return; }
    if (wasAway && seat() !== "glass") later(FOCUS_GLIDE, () => { if (!inRoom(phase())) setFocused(true); });
    else setFocused(true);
  }));
  createEffect(on(focused, (f) => { if (f) later(LEVEL_MOVE.seconds, () => { if (focused()) setOnCd(true); }); }));
  /** The install has shown on the CD player for CD_HOLD: the game may launch. */
  const [cdSeen, setCdSeen] = createSignal(false);
  createEffect(on(onCd, (c) => { if (!c) setCdSeen(false); else later(CD_HOLD, () => { if (onCd()) setCdSeen(true); }); }));
  // The permission's AskQuestion on the TV while a disc waits on it.
  createEffect(on(() => [room(), onCd() && waiting()] as const, ([r, w]) => {
    if (!r) return;
    const m = r.tv.message;
    if (w) m.ask(askText(w), "yes", r.tv.clock());
    else if (m.kind === "ask") m.close(r.tv.clock());
  }));
  /** A message is on the TV (TellUser, AskQuestion): it has the input. */
  const asking = () => (room()?.tv.message.kind ?? null) !== null;
  /** An input on the TV's message, with its sounds. */
  function tvMessage(input: "select" | "back" | "left" | "right") {
    const r = room();
    if (!r) return;
    const out = r.tv.message.act(input, r.tv.clock());
    for (const c of out.cues) if (c !== "complete") r.sound.cue(c);
    if (out.answer) answered(out.answer);
  }
  // A failure shows on the TV as retail's TellUser, OK lit; OK closes it on
  // the CD player with the failed step lit. Gone (Back, a new disc), it closes.
  createEffect(on(() => [room(), onCd() && failure()] as const, ([r, f]) => {
    if (!r) return;
    const m = r.tv.message;
    if (f) m.tell(f.text, r.tv.clock());
    else if (m.kind === "tell") m.close(r.tv.clock());
  }));
  /** `back`, once: a key, a pad and the menu's own handling may all see the same press. */
  let backAt = -Infinity;
  function goBack() { if (performance.now() - backAt > 400) back(); }
  // The address left the game's (Back, Forward, or `back`): the room as it was.
  // Not deferred: deferred, the first change's `was` is undefined, so a page
  // opened at the game's address (a reload, a link, Games' PLAY) never left
  // it, and a disc waiting on its permission stayed on the TV. The address
  // back at the game's without `play` pushing it (the browser's Forward):
  // as a reload there (`atGamePath`).
  createEffect(on(() => props.where().at, (now, was) => {
    if (was === "play" && now !== "play") { pushed = false; leave(); }
    else if (was !== undefined && was !== "play" && now === "play" && !pushed) atGamePath();
  }));

  /** The room as it was before: the disc out, the game or the editor gone. */
  function leave() {
    readId++;
    discTurn++;
    storage.offer(null);
    showStorage();
    bootLeft();
    player?.stop();
    player = null;
    setIntro(NO_INTRO);
    timers.forEach(clearTimeout);
    timers.length = 0;
    viewTurn++;
    batch(() => {
      setWarming(null);
      setShown("off");
    });
    setGlass(null);
    setSeat("tv");
    closeSeat = "tv";
    setOffer(null);
    setWaiting(null);
    room()?.couch(false);
    room()?.into(null);
    setLifted(false);
    setReport(false);
    setStage(null);
    setRetry(false);
    setFetched(null);
    setBuilt(null);
    setImports([]);
    setBusy(null);
    setProg(null);
    setOpened(null);
    setFailure(null);
    installView.reset();
    setEditor(false);
    setMonitor(null);
    room()?.pc(false);
    nav.setSel(0);
  }

  const items = (): Item[] => {
    const off = offer();
    if (off) return offerItems(off);
    const o = opened();
    if (o) {
      return [
        { label: "Browse tags", hint: `${o.report.maps.length} maps on this disc`, go: () => setReport(true) },
        { label: "Back", hint: "Take the disc out", go: back },
      ];
    }
    const source = choice();
    const list: Item[] = [
      { label: "Open your Halo 2 ISO", hint: "One .iso or .xiso of your own disc. A file shows nothing beside it: open the folder for the rest", go: () => void choose("iso-file") },
      { label: "Open game folder", hint: "The extracted Halo 2 game files", go: () => void choose("game-directory") },
      { label: "Open a disc collection", hint: "Halo 2 with other discs and map folders beside it", go: () => collectionInput.click() },
      ...EXTRA_KINDS.map((k): Item => {
        const f = extras()[k];
        return f
          ? { label: `${EXTRA_INFO[k].label}: ${f.name}`, hint: `Added beside Halo 2; take it out`, go: () => void toggleExtra(k) }
          : { label: `Add the ${EXTRA_INFO[k].label} disc`, hint: `${EXTRA_INFO[k].hint}, read in this browser only`, go: () => void toggleExtra(k) };
      }),
      { label: "Open the editor", hint: "Edit your own maps' tags, in the browser", go: startEditor },
    ];
    if (!source) return list;
    const r = source.record;
    const why = lastFailure(r);
    const action = placeControls();
    if (action.isos.length) return [
      ...action.isos.map((path) => ({ label: path, hint: action.note, go: () => void resume(source, path) })),
      ...list,
    ];
    return [
      why
        ? { label: `Try ${r.name} anyway`, hint: brokeText(r.name, why.message), go: () => fromTheCase(source) }
        : { label: action.load || `Continue with ${r.name}`, hint: action.note || "Open the available disc", go: () => fromTheCase(source) },
      ...list,

    ];
  };
  // The TV's dashboard, driven from the sofa (the TV's "use the dashboard"):
  // the camera goes to the TV, the keys or pad move its menu, A opens the
  // item on the site through the glass, B gives the room back.
  const [driving, setDriving] = createSignal(false);
  let tvSel = 0, leftTv = -Infinity, tvOn = true;
  function drive(on: boolean) {
    setDriving(on);
    room()?.drive(on);
    if (on) { const items = menuFor(!!identity.me()); tvSel = Math.max(0, items.indexOf(keptMenu() ?? items[0]!)); }
  }
  /** Back from driving the TV (B, Escape, the wheel turned out): straight to
   * the sofa, not the room's middle view, which from the TV looks the same. */
  function leaveTv() {
    drive(false);
    leftTv = performance.now();
    setIdle(true);
  }
  /** The TV's item has been opened: the camera is on its way into the glass. */
  let picked = false;
  let pickTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(pickTimer));
  /** A click on a bar of the TV's menu, as on the site's (Dashboard
   * `pickItem`): the ring turns to the item, then it opens. */
  function pickBar(i: number) {
    const r = room(), id = menuFor(!!identity.me())[i];
    if (!r || !id || picked || !driving()) return;
    clearTimeout(pickTimer);
    if (tvSel === i || matchMedia("(prefers-reduced-motion: reduce)").matches) { tvSel = i; r.menuSelect(i); pickOnTv(); return; }
    tvSel = i;
    keepMenu(id);
    r.menuSelect(i);
    r.sound.cue("move");
    pickTimer = setTimeout(pickOnTv, 230);
  }
  function pickOnTv() {
    const r = room(), id = menuFor(!!identity.me())[tvSel];
    if (!r || !id || picked) return;
    picked = true;
    keepMenu(id);
    r.press();
    r.into("tv");
    // The room's sound fades as the camera goes in; the site's takes over.
    r.sound.hush(true);
    // Every item goes in to the site's main menu, as the TV shows it. The
    // site takes over as the glass covers the window, when the picture there
    // is the site's own (room.ts, `flatten` and the flat pass), and a view
    // transition holds it until the site has drawn the same (RoomDoor.tsx,
    // `outOfTheRoom`). From there the site goes on to the item as its own A
    // would: GAMES (`/dash/games`) flies on to the Games screen; the rest
    // the site opens itself (`takeOpening`). PLAY MORE (escape) stays on the menu.
    whenCovered("tv", TV_GLIDE, () => !gone, () => r.whenInside(() => {
      if (gone) return;
      if (id === "games") outOfTheRoom(navigate, "/dash/games");
      else outOfTheRoom(navigate, "/", id === "escape" ? null : id);
    }));
  }
  const nav = listNav({
    items,
    pick: (i) => items()[i]?.go(),
    back: () => { if (driving()) leaveTv(); else if (!inRoom(phase())) goBack(); },
    // In the room the keys and a pad light the room's things, as the pointer
    // does; while the TV's dashboard is driven, they move its menu instead.
    steer: () => {
      const r = room();
      if (r && driving()) return { move: (by) => { tvSel = r.menuMove(by); const id = menuFor(!!identity.me())[tvSel]; if (id) keepMenu(id); }, act: pickOnTv };
      return r && inRoom(phase()) ? { move: (by) => r.steer(by), act: () => void r.choose(), aim: (way) => r.aim(way) } : null;
    },
    // Waking from idle takes the first key; the game and the editor take
    // theirs once they fill the window, and the game on the tube takes them from the couch.
    paused: () => idle() || report() || shown() === "full" || onTube() || introHolds(intro()) || asking(),
  });

  const phase = (): Phase => phaseOf({ idle: idle(), busy: busy() !== null, opened: !!opened(), booting: lifted() || DEMO === "boot" || DEMO === "launch" || DEMO === "quit", editor: editor(), held: !!failure() || !!waiting() || coming() });

  /** The install as the TV's CD player shows it, while there is one. */
  const cdView = () => {
    const ph = phase();
    if (inRoom(ph) || ph === "editor" || !focused()) return null;
    const v = installView.view(install(), clock());
    // Waiting on the permission: the player at 0%, no step lit or timed yet.
    return waiting() && !busy() ? { ...v, lit: -1, rows: v.rows.map((r) => ({ ...r, time: "" })) } : v;
  };

  /** The game launches: the runtime has taken the boot (LiftedGame's `run`,
   * past h2rt_init). The TV goes to the launcher's black (retail's
   * theLauncherLevel), which the intro's first frame or the game's own
   * picture then takes; the CD player is not seen again this launch. It
   * waits for the install to have shown on the CD player (`cdSeen`); a
   * failure before the picture ends it, and a retry of a disc that broke
   * launches only with the picture (bootFlow.ts `launches`). */
  const launching = () => launches({ opened: !!opened(), cdSeen: cdSeen(), stage: stage(), failed: !!failure(), retry: retry() });
  // The launch, once the CD player has been seen (`launching`): the intro
  // races from here, and the game's first picture counts only after it, so
  // neither comes in while the camera is still on its way to the TV.
  createEffect(on([launching, stage], ([l, s], was) => {
    if (!l) return;
    if (!was?.[0]) bootIntro();
    if (s === "picture") send("ready");
  }));

  // The room follows the page: its phase, the install on the TV, the disc it remembers.
  createEffect(() => {
    room()?.set({ phase: phase(), remembered: kept()?.name ?? null, cd: cdView(), launching: launching() });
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

  /** How far the game has come up while the intro plays: the CD player's
   * bar and the lit step's detail. */
  const loadPct = () => Math.floor((cdView()?.p ?? 0) * 100);
  const loadStep = () => detailOf(install());

  const warnings = () => {
    const disc = opened();
    return disc ? check(disc.report).filter(result => !result.ok) : [];
  };

  /** The remembered disc's last boot broke, as the room's line says it
   * while the room is up and awake (`line`). */
  const brokeLine = () => {
    const r = kept(), why = lastFailure(r);
    return r && why && inRoom(phase()) && !idle() && !opened() && !failure() ? brokeText(r.name, why.message) : null;
  };
  /** The one line under the room: press start when it sits idle; awake, a
   * remembered disc whose last boot broke. */
  const line = () => (idle() && inRoom(phase()) ? prompt(device(), "start") : (brokeLine() ?? (!live() ? failure()?.text ?? "" : "")) || note());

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
      classList={{ dragging: drag(), "land-title": idle(), "land-live": live(), "land-waiting": !roomReady() && !roomErr(), "land-disc": !!opened(), "land-tv": fromTv }}
      onDragEnter={(e) => {
        if (e.dataTransfer?.types.includes("Files")) { dragDepth++; setDrag(true); }
      }}
      onDragOver={(e) => e.preventDefault()}
      onDragLeave={() => { if (dragDepth > 0 && --dragDepth === 0) setDrag(false); }}
      onDrop={(e) => {
        e.preventDefault();
        dragDepth = 0;
        setDrag(false);
        if (inRoom(phase())) {
          const turn = ++discTurn;
          void droppedFiles(e.dataTransfer).then(async ({ files, handle }) => {
            if (turn !== discTurn || gone) return;
            const selected = await discs.drop(handle, files);
            if (turn !== discTurn || gone) return;
            if (selected) await takeChoice(selected);
            else if (hasFolderPaths(files)) await takePlainFolder(files, turn);
            else await take(files, "Reading what you dropped");
          }).catch((error: Error) => { if (turn === discTurn) fail("read", error.message); });
        }
      }}
    >
      <canvas ref={canvas} class="land-room" classList={{ ready: live() }} aria-hidden="true" />
      <Show when={drag()}><p class="land-drop-message">Drop your Halo 2 ISO or game folder</p></Show>
      <div class="land-shade" aria-hidden="true" />
      <div ref={tvHost} class="land-tv-dialog" />
      <Show when={!report() && shown() !== "full" && !onTube() && DEMO !== "boot" && DEMO !== "launch" && !(DEMO === "quit" && opened()) && !introHolds(intro())}>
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
          <p id="land-hint" class="land-hint" classList={{ "land-hint-fail": (!live() && !!failure()) || !!brokeLine() }} aria-live="polite">{line()}</p>
        </nav>
      </Show>
      <Show when={hintOn() && shown() !== "off"}>
        <p class="land-place-hint" role="status" aria-live="polite">{hintText(place(), device(), ps())}</p>
      </Show>
      <Show when={tvShows(intro()) === "movie"}>
        <div class="land-intro" role="status" aria-live="polite">
          <div class="land-intro-bar" role="progressbar" aria-label={loadStep()} aria-valuemin={0} aria-valuemax={100} aria-valuenow={loadPct()}>
            <i style={{ width: `${loadPct()}%` }} />
          </div>
          <p class="land-intro-step" classList={{ "land-intro-skip": canSkip(intro()) }}>{canSkip(intro()) ? prompt(device(), "skip") : `${loadStep()} · ${loadPct()}%`}</p>
        </div>
      </Show>
      <Show when={editor() && shown() !== "full" && !report()}>
        <button type="button" class="land-back" onClick={back}>Back</button>
      </Show>
      <Show when={report() && opened()}>
        {(o) => <div class="land-report"><Report opened={o()} onBack={() => setReport(false)} /></div>}
      </Show>
      <Show when={lifted() && opened()}>
        {(o) => (
          <div class="land-game" classList={{ "land-game-on": shown() !== "off", "land-game-glass": shown() === "glass", "land-game-full": shown() === "full", "land-game-tube": onTube() }} style={placed()}>
            <LiftedGame opened={o()} launch={launch} onNote={setNote} onQuit={quit} onStage={onStage} onInstall={onInstall} onError={gameFailed}
              tube={() => feeding(shown(), warming())} small={() => drawsSmall(shown(), warming())}
              onPicture={(frame) => { const r = room(); if (r) r.feed(frame); else frame.close(); if (warming() === "tube") warm?.ready(); }}
              onSized={() => { if (warming() === "full") warm?.ready(); }}
              viewTaken bind={(api) => { game = api; }} />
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
        <Show when={inRoom(phase()) && !driving()}>
          <button type="button" class="land-music" onClick={() => void choose("iso-file")}>Open disc image</button>
          <button type="button" class="land-music" onClick={() => void choose("game-directory")}>Open game folder</button>
          <button type="button" class="land-music" onClick={() => collectionInput.click()}>Open a disc collection</button>
          <details class="land-disc-choice">
            <summary class="land-music" title="The maps and prefabs saved in Forge in this browser">Forge maps</summary>
            <ForgeShelf />
          </details>
        </Show>
        <Show when={inRoom(phase()) && !driving() && placeControls().note}>
          <div class="land-disc-choice">
            <Show when={live() && placeControls().load}>
              {(label) => <button type="button" class="land-music" onClick={() => { const r = choice(); if (r) void resume(r); }}>{label()}</button>}
            </Show>
            <For each={live() ? placeControls().isos : []}>
              {(path) => <button type="button" class="land-music" onClick={() => { const r = choice(); if (r) void resume(r, path); }}>{path}</button>}
            </For>
            <span>{placeControls().note}</span>
            <Show when={placeControls().load === "Try again"}>
              <button type="button" class="land-music" onClick={() => { setDiscSettings(true); setChangingPlace(true); }}>Choose another place</button>
            </Show>
          </div>
        </Show>
        <div class="land-disc-storage" classList={{ "land-disc-storage-in-game": shown() === "full" }}
          hidden={!discStorage().handles && !discStorage().keep && !discStorage().remove && discStorage().progress === null && !discStorage().message}>
          <Show when={discStorage().handles || discStorage().remove}>
            <button type="button" class="land-music" aria-expanded={discSettings()} onClick={() => setDiscSettings(!discSettings())}>Disc settings</button>
          </Show>
          <Show when={discSettings() && discStorage().handles}>
            <Show when={discStorage().place}>
              <span>{discStorage().place}</span>
              <button type="button" class="land-music" onClick={() => setChangingPlace(!changingPlace())}>Change</button>
              <button type="button" class="land-music" onClick={() => void forgetPlace()}>Forget</button>
            </Show>
            <Show when={changingPlace() || !discStorage().place}>
              <For each={PLACE_OPTIONS}>
                {([mode, label]) => <button type="button" class="land-music" disabled={!!busy()} onClick={() => void choose(mode)}>{label}</button>}
              </For>
            </Show>
          </Show>
          <Show when={discStorage().keep_note}><span>{discStorage().keep_note}</span></Show>
        <Show when={discStorage().keep && (!discStorage().handles || discSettings()) && !busy() && !introHolds(intro())}>
          {(label) => <button type="button" class="land-music" onClick={() => void storage.keep(showStorage)}>{label()}</button>}
        </Show>
        <Show when={discStorage().remove && discSettings()}>
          {(label) => <>
            <span>{discStorage().copy_name}</span>
            <button type="button" class="land-music" onClick={() => void storage.remove(showStorage)}>{label()}</button>
          </>}
        </Show>
        <Show when={discStorage().progress !== null}>
          <progress aria-label="Copying the disc" max={100} value={discStorage().progress ?? 0} />
          <span>{discStorage().progress}%</span>
          <button type="button" class="land-music" onClick={() => storage.cancel()}>Cancel</button>
        </Show>
        <Show when={discStorage().message}><span role="status">{discStorage().message}</span></Show>
        </div>
        <Show when={roomErr()}><span role="status">3D room unavailable</span></Show>
        <p class="land-notice"><a href={REPO}>h2r on GitHub</a></p>
      </footer>
      <For each={EXTRA_KINDS}>
        {(k) => (
          <input
            ref={(el) => { extraInputs[k] = el; }}
            type="file"
            accept=".iso,.xiso"
            data-extra={k}
            hidden
            onChange={(e) => { takeExtra(k, [...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }}
          />
        )}
      </For>
      <input
        ref={(el) => { collectionInput = el; el.setAttribute("webkitdirectory", ""); }}
        type="file"
        multiple
        hidden
        onChange={(e) => { void take([...(e.currentTarget.files ?? [])], "Reading the disc collection"); e.currentTarget.value = ""; }}
      />
      <input ref={isoInput} type="file" accept=".iso,.xiso" hidden onChange={(e) => { void take([...(e.currentTarget.files ?? [])], "Reading the disc image"); e.currentTarget.value = ""; }} />
      <input
        ref={(el) => { dirInput = el; el.setAttribute("webkitdirectory", ""); }}
        type="file"
        multiple
        hidden
        onChange={(e) => { void takePlainFolder([...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }}
      />
    </main>
  );
}
