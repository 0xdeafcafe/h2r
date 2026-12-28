// Studio's host on the page (docs/apps/studio-web/web-editor.md, "How files get
// in"): everything Studio (crates/apps/studio/src/web/page.rs) asks of the
// page, as `globalThis.h2rStudioHost`.
//
// Studio runs on the main thread beside Dear ImGui and cannot read a File
// synchronously, so it never reads the disc. This host picks it (the
// site's own pickers and the remembered disc in remember.ts, the same one
// the game plays from), opens it in the site's worker (disc.ts, which
// reads a few kilobytes at a time with FileReaderSync), and hands Studio
// the disc's maps and, for the map picked, the byte ranges the worker's
// load read. The bytes of a picture, a model or a sound follow when Studio
// shows one and asks for them. A save goes back to the worker as patches
// and comes out as a download.

import { ask, open, type Opened, type Where } from "../disc";
import type { DiscFile, DocLaid, DocOpened, DocPatched, DocSaved, DocSummed, FilesRead, LevelFile, ScenarioOpened, StructureExported } from "../protocol";
import { canRemember, type PlaceMode } from "../remember";
import { browserDisc, plainFolder, placeAction, type DiscChoice } from "../browserDisc";
import { pick } from "../files";
import { droppedFiles, gameFolder, hasFolderPaths, missingFromFolder, type GameFolder } from "../gameFolder";
import type { MapReport } from "../report";
import { buildings, stopCut } from "./buildings";
import { endFilm, filmFile, filmFrame, startFilm, stopFilm } from "./filmVideo";
import type { FilmAsk } from "./filmCodec";
import { cameras, keepVideo, startBody, stopBody, tookBody, type BodyAsk, type BodyHeard } from "./bodyCamera";
import { keep, kept as keptFiles } from "./kept";
import { live, onSignIn, pageEnv, SIGN_IN, type LiveAsk } from "./liveDesk";
import { asFile, build, forget, isNew, joined, parted, stopBuild, whole, type Package } from "./madeMaps";
import { buildPackage, builtLevel, forgetLevels, stopPackage } from "./packageLevels";
import { stopLists, tagLists } from "./tagLists";
import { makeXbox, stopXbox, why as xboxWhy, xboxFile } from "./xbox";
import { askedFiles, discFiles, droppedOwn, droppedVideo, EXECUTABLE, fileName, fontName, hostEvents, levelFiles, routeDrop, type BuildAsk, type BytesAsk, type HostEvent, type MadeAsk, type MapAsk, type PackAsk, type StructureAsk, type XboxAsk } from "./model";

let queue: HostEvent[] = [];
let opened: Opened | null = null;
let maps: MapReport[] = [];
let current: MapReport | null = null;
/** The open map with a package's patch laid over it, as a file of the
 * worker's: it is read, and saved, in the place of the disc's. */
let laid: { map: MapReport; handle: number } | null = null;
/** The open map when it was built here (madeMaps.ts), as a file of the
 * worker's: no disc has it. */
let made: { map: MapReport; handle: number } | null = null;
const discs = browserDisc();
const storage = discs.storage;
const showStorage = () => push({ kind: "discStorage", data: JSON.stringify({ ...storage.view(), ...placeAction(kept) }) });
const refreshStorage = () => storage.refresh().then(showStorage);
let kept: DiscChoice | null = null;
let discTurn = 0;
let opening = false;
let readAbort: AbortController | null = null;

async function read(name: string, run: (signal: AbortSignal) => Promise<void>) {
  readAbort?.abort();
  const abort = new AbortController();
  readAbort = abort;
  push({ kind: "reading", name });
  try {
    await run(abort.signal);
  } catch (e) {
    if (!abort.signal.aborted) throw e;
    if (readAbort === abort) push({ kind: "readCancelled" });
  } finally {
    if (readAbort === abort) readAbort = null;
  }
}

const release = (held: { handle: number } | null) =>
  held ? ask({ op: "doc.unlay", handle: held.handle }) : Promise.resolve();

const SESSION_FILE = "/data/studio/browser-session.json";
const LAST_CRASH = SESSION_FILE + ".crash";
const FAILED_RESTORES = SESSION_FILE + ".failed";
let restoringWorkspace: string | null = null;
let restoreFailures = 0;
let restorationStarted: number | undefined;
let nextWorkspace: Uint8Array | undefined;
let askBeforeLeaving = false;

function beforeLeaving(event: BeforeUnloadEvent) {
  event.preventDefault();
  event.returnValue = true;
}

function saveQuestion(ask: boolean) {
  if (ask === askBeforeLeaving) return;
  askBeforeLeaving = ask;
  if (ask) window.addEventListener("beforeunload", beforeLeaving);
  else window.removeEventListener("beforeunload", beforeLeaving);
}

/** Where the worker finds `map` as it is with no patch laid over it. */
const bareOf = (disc: Opened, map: MapReport): Where => (made?.map === map ? { handle: made.handle } : disc.where(map));

/** Where the worker finds `map`. */
const whereIs = (disc: Opened, map: MapReport): Where => (laid?.map === map ? { handle: laid.handle } : bareOf(disc, map));

const push = (e: HostEvent) => queue.push(e);
const openFailed = (e: unknown) => push({ kind: "openFailed", why: (e as Error).message ?? String(e) });
const fail = (e: unknown) => {
  // The visitor closed a picker: nothing to say.
  if (e instanceof DOMException && e.name === "AbortError") return;
  push({ kind: "failed", why: (e as Error).message ?? String(e) });
};

function setChoice(choice: DiscChoice | null) {
  kept = choice;
  push({ kind: "remembered", name: kept?.record.name ?? null });
  showStorage();
}

async function startDisc(reopen = true) {
  const turn = discTurn;
  const found = await discs.resolve();
  if (turn !== discTurn) return;
  if (found && reopen) await openChoice(found);
  else setChoice(found);
}

async function openChoice(choice: DiscChoice) {
  setChoice(choice);
  if (choice.files) {
    const folder = choice.source === "handle" || choice.source === "folder" ? choice.folder : undefined;
    await openFiles(choice.files, choice.record.name, folder, choice.source === "copy");
  }
}

/** Open what was picked or dropped as the disc, and list its maps. */
async function openFiles(files: File[], name: string, folder?: GameFolder, fromCopy = false) {
  if (files.length === 0 || opening) return;
  opening = true;
  try {
    await read(name, (signal) => readDiscFiles(files, name, folder, fromCopy, signal));
  } finally {
    opening = false;
  }
}

async function readDiscFiles(files: File[], name: string, prepared: GameFolder | undefined, fromCopy: boolean, signal: AbortSignal) {
  const folder = prepared ?? (hasFolderPaths(files) ? gameFolder(files) : null);
  if (folder?.image) files = [folder.image];
  else if (folder) files = folder.files;
  const note = folder ? [missingFromFolder(folder.missing), folder.note].filter(Boolean).join(" ") : "";
  const next = await open(files, (p) => {
    if (!signal.aborted && p.step === "maps" && p.current) push({ kind: "reading", name: `${name}: ${p.current} (${p.done + 1} of ${p.total})` });
  }, signal);
  if (signal.aborted) {
    await next.release?.();
    signal.throwIfAborted();
  }
  discTurn++;
  stopCut();
  stopLists();
  stopBuild();
  forgetLevels();
  stopXbox();
  const before = opened;
  opened = next;
  void before?.release?.().catch(fail);
  void release(laid).catch(fail);
  void release(made).catch(fail);
  const source = pick(files);
  storage.offer(source.kind === "iso" && !folder?.missing.length ? source.image : null, fromCopy);
  showStorage();
  maps = opened.report.maps;
  current = null;
  laid = null;
  made = null;
  queue.push(...hostEvents(name, opened.report));
  if (note) push({ kind: "discNote", text: note });
}

/** The package Studio hands over, its files out of `bytes`. */
const packageOf = ({ name, layer, files }: MadeAsk, bytes: Uint8Array): Package => ({ name, layer, files: parted(files, bytes) });

/** The map built here that `p` is the package of, held by the worker. */
async function holdMade(p: Package, path: string): Promise<{ map: MapReport; handle: number }> {
  const file = await whole(p);
  // The maps it was built as before are let go once its package is known to
  // be kept: what a visit begins with is.
  if (!isNew(p.name)) await forget(p.name, p.layer).catch(() => {});
  const map: MapReport = { path, name: p.name, kind: "multiplayer", scenario: "", bytes: file.size, tags: 0, groups: [] };
  return { map, handle: await ask<number>({ op: "hold", file }) };
}

/** Open a map, with a patch laid over it when Studio keeps one. A patch that
 * does not go on is said, and the disc's own map opens. `bytes` has the patch
 * and then the files of a map built here. */
async function openMap({ path, sha256, patch: patchLen, made: own }: MapAsk, bytes: Uint8Array, signal: AbortSignal) {
  const disc = opened;
  if (!disc) throw new Error("Open your disc first: a map's sounds and pictures are on it.");
  const file = fileName(path);
  const built = own ? await holdMade(packageOf(own, bytes.subarray(patchLen)), path) : null;
  const m = built?.map ?? maps.find((x) => x.path === path);
  if (!m) throw new Error(`${path} is not a map of the open disc.`);
  const bare = built ? { handle: built.handle } : disc.where(m);
  let next: typeof laid = null;
  if (sha256 && patchLen > 0) {
    try {
      const r = await ask<DocLaid>({ op: "doc.lay", ...bare, name: file, sha256, patch: bytes.slice(0, patchLen).buffer });
      next = { map: m, handle: r.handle };
    } catch (e) {
      push({ kind: "unlaid", file, why: (e as Error).message ?? String(e) });
    }
  }
  // The map before is read until this one is there.
  let r: DocOpened;
  try {
    signal.throwIfAborted();
    r = await ask<DocOpened>({ op: "doc.open", ...(next ? { handle: next.handle } : bare) });
    signal.throwIfAborted();
  } catch (e) {
    await release(next);
    await release(built);
    throw e;
  }
  const before = [laid, made];
  laid = next;
  made = built;
  current = m;
  for (const held of before) void release(held).catch(fail);
  push({ kind: "opened", file, ranges: new Uint8Array(r.ranges), laid: laid !== null });
}

/** Read the open map's level: its placements and structure. */
async function openScenario() {
  const disc = opened;
  const m = current;
  if (!disc || !m) throw new Error("No map is open.");
  const file = fileName(m.path);
  await read(`the level ${file}`, async (signal) => {
    const files = levelFiles(maps, m).map(({ name, map }) => ({ name, ...whereIs(disc, map) }));
    const r = await ask<ScenarioOpened>({ op: "scenario.open", files });
    signal.throwIfAborted();
    push({ kind: "scenario", file, files: new Uint8Array(r.files) });
  });
}

/** Read the parts of the disc's files that Studio asks for. Every ask is
 * answered, so what waits for it can say why it has nothing. */
async function readBytes(q: BytesAsk) {
  try {
    const disc = opened;
    if (!disc || !current) throw new Error("The disc this map came from is not open any more.");
    const files: LevelFile[] = discFiles(maps, current).map(({ name, map }) => ({ name, ...whereIs(disc, map) }));
    if (disc.executable) files.push({ name: EXECUTABLE, handle: disc.executable.handle, inside: disc.executable.inside });
    for (const { path } of disc.report.fonts ?? []) files.push({ name: fontName(path), ...disc.font(path) });
    const r = await ask<FilesRead>({ op: "files.read", files: askedFiles(files, q) });
    push({ kind: "bytes", id: q.id, files: new Uint8Array(r.files) });
  } catch (e) {
    push({ kind: "bytes", id: q.id, why: (e as Error).message ?? String(e) });
  }
}

async function save(name: string, patches: Uint8Array) {
  if (!opened || !current) throw new Error("No map is open.");
  const r = await ask<DocSaved>({ op: "doc.save", ...whereIs(opened, current), patches: patches.slice().buffer });
  download(r.blob, name);
  push({ kind: "saved", name, bytes: r.bytes });
}

/** Export the saved structure, also when the package was saved after the map opened. */
async function exportStructure({ file, sha256, fromDisc }: StructureAsk, patch: Uint8Array, signal: AbortSignal) {
  const disc = opened;
  const map = current;
  if (!disc || !map || fileName(map.path) !== file) throw new Error("Open the level to export its structure.");
  const files = levelFiles(maps, map).map(({ name, map }) => ({ name, ...bareOf(disc, map) }));
  let temporary: number | undefined;
  try {
    if (sha256 && patch.length > 0) {
      const laid = await ask<DocLaid>({ op: "doc.lay", ...files[0]!, sha256, patch: patch.slice().buffer });
      temporary = laid.handle;
      files[0] = { name: file, handle: temporary };
    }
    signal.throwIfAborted();
    const result = await ask<StructureExported>({ op: "structure.export", files, fromDisc });
    signal.throwIfAborted();
    const name = `${file.replace(/\.map$/i, "")}.glb`;
    download(result.blob, name);
    push({ kind: "structureExported", name, notes: result.notes });
  } finally {
    if (temporary !== undefined) await ask({ op: "doc.unlay", handle: temporary });
  }
}

/** Make the patch that a package keeps of the open map's geometry: from the
 * disc's own map, whatever is laid over it. The answer names the map, so
 * Studio knows whose it is. */
async function patch(text: string, changes: Uint8Array) {
  const m = current;
  if (!opened || !m) throw new Error("No map is open.");
  const file = fileName(m.path);
  try {
    const r = await ask<DocPatched>({ op: "doc.patch", ...bareOf(opened, m), over: laid?.handle, text, changes: changes.slice().buffer });
    push({ kind: "patched", file, sha256: r.sha256, patch: new Uint8Array(r.patch) });
  } catch (e) {
    push({ kind: "patched", file, why: (e as Error).message ?? String(e) });
  }
}

/** The SHA-256 of the open map as the disc has it, whatever is laid over it. */
async function sum() {
  const m = current;
  if (!opened || !m) throw new Error("No map is open.");
  const file = fileName(m.path);
  try {
    const { sha256 } = await ask<DocSummed>({ op: "doc.sum", ...bareOf(opened, m) });
    push({ kind: "summed", file, sha256 });
  } catch (e) {
    push({ kind: "summed", file, why: (e as Error).message ?? String(e) });
  }
}

/** Hand Studio the buildings of a level of the disc, kept from before or cut
 * out of it now. What stops the cut asks for nothing more. */
async function cut(level: string) {
  try {
    const disc = opened;
    const m = maps.find((x) => fileName(x.path).toLowerCase() === `${level.toLowerCase()}.map`);
    if (!disc || !m) throw new Error(`${level} is not on the open disc.`);
    const files = levelFiles(maps, m).map(({ name, map }) => {
      const { handle, inside } = disc.where(map);
      const file = disc.file(handle);
      if (!file) throw new Error("The disc is not open any more.");
      return { name, file, inside };
    });
    const got = await buildings(level, files, (at) => push({ kind: "cutting", level, ...at }));
    push({ kind: "cut", level, ...got });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") return;
    push({ kind: "cut", level, why: (e as Error).message ?? String(e) });
  }
}

/** Every map of the open disc by its file name in small letters, for a worker
 * of its own. */
function everyMap(disc: Opened): DiscFile[] {
  return maps.map((map) => {
    const { handle, inside } = disc.where(map);
    const file = disc.file(handle);
    if (!file) throw new Error("The disc is not open any more.");
    return { name: fileName(map.path).toLowerCase(), file, inside };
  });
}

/** Build a package on the levels of the open disc, and hand Studio a row for
 * each it changes. What stops the build asks for nothing more. */
async function pack({ ask: what, files }: PackAsk, bytes: Uint8Array = new Uint8Array()) {
  try {
    if (!opened) throw new Error("Open your Halo 2 disc first: a package is built on its levels.");
    const rows = await buildPackage(what, everyMap(opened), parted(files, bytes), (at) => push({ kind: "packing", ...at }));
    push({ kind: "packed", rows: JSON.stringify(rows) });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") return;
    push({ kind: "packed", why: (e as Error).message ?? String(e) });
  }
}

/** Make a level of the open disc for the original Xbox, and hand Studio what
 * came of it. The file stays here. What stops the job asks for nothing more. */
async function xbox({ ask: what, own, files }: XboxAsk, bytes: Uint8Array = new Uint8Array()) {
  try {
    if (!opened) throw new Error("open your Halo 2 disc first");
    const before = own ? own.files.reduce((n, f) => n + f.len, 0) : 0;
    const got = await makeXbox(what, everyMap(opened), own ? packageOf(own, bytes) : null, parted(files, bytes.subarray(before)), (at) => push({ kind: "makingXbox", ...at }));
    push({ kind: "madeXbox", check: JSON.stringify(got.check), ofDisc: got.of_disc });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") return;
    push({ kind: "madeXbox", why: xboxWhy(e) });
  }
}

/** Build a map of the visitor's own out of the open disc, and hand Studio what
 * changed of its files. What stops the build asks for nothing more. */
async function buildMap({ ask: what, own, mesh }: BuildAsk, bytes: Uint8Array = new Uint8Array()) {
  try {
    const disc = opened;
    if (!disc) throw new Error("Open your Halo 2 disc first: a map is built out of it.");
    const files = everyMap(disc);
    if (mesh) {
      const after = own?.files.reduce((n, file) => n + file.len, 0) ?? 0;
      files.push(asFile(`meshes/${mesh}`, bytes.subarray(after).slice()));
    }
    const got = await build(what, files, own ? packageOf(own, bytes) : null, (at) => push({ kind: "building", ...at }));
    const all = joined(got.files);
    push({ kind: "built", name: got.name, notes: got.notes, files: all.named, bytes: all.bytes, gone: got.gone, unkept: got.unkept });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") return;
    push({ kind: "built", why: (e as Error).message ?? String(e) });
  }
}

/** Hand Studio what tags every map of the disc holds. Without `go`, when this
 * browser keeps all of it, and else how many maps are still to be read. */
async function lists(go: boolean) {
  const disc = opened;
  if (!disc) throw new Error("No disc is open.");
  const of = maps.map((m) => {
    // The disc's own map, whatever is laid over it.
    const at = disc.where(m);
    const file = disc.file(at.handle);
    if (!file) throw new Error("The disc is not open any more.");
    return { file: { name: fileName(m.path), file, inside: at.inside }, key: () => ask<string>({ op: "tags.key", ...at }) };
  });
  await tagLists(of, go, push);
}

function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  // Freed once the browser has had the download long enough to start it.
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** A finished video in a tab of its own, which this browser plays. */
function playFilm(file: Blob) {
  const url = URL.createObjectURL(file);
  if (!window.open(url, "_blank")) throw new Error("The browser did not open a tab for the video. Allow pop-ups for this site, or download it.");
}

/** What the camera says, to Studio. */
const heard = (what: BodyHeard) => push({ kind: "body", ...what });

/** The video a person picked or dropped stays here; Studio has its name. */
function takeVideo(file: File) {
  keepVideo(file);
  heard({ state: "picked", name: file.name });
}

/** Asks Live for Studio: `text` is the ask's number, a space and the ask. */
async function askLive(text: string, bytes: Uint8Array) {
  const at = text.indexOf(" ");
  const turn = Number(text.slice(0, at));
  try {
    const answer = await live(pageEnv(), JSON.parse(text.slice(at + 1)) as LiveAsk, bytes, (n) => push({ kind: "live", state: "sent", turn, n }));
    push({ kind: "live", state: "answer", turn, ...answer });
  } catch (e) {
    push({ kind: "live", state: "failed", turn, why: (e as Error).message ?? String(e) });
  }
}

/** A plain file input, where the browser has no File System Access API. */
function input(accept: string, folder: boolean): Promise<File[]> {
  return new Promise((ok) => {
    const el = document.createElement("input");
    el.type = "file";
    el.multiple = true;
    if (accept) el.accept = accept;
    if (folder) el.webkitdirectory = true;
    el.onchange = () => ok([...(el.files ?? [])]);
    el.oncancel = () => ok([]);
    el.click();
  });
}

const nameOf = (files: File[]) => (files.length === 1 ? files[0]!.name : `${files.length} files`);

async function choosePlace(mode: PlaceMode) {
  if (opening) return;
  const turn = ++discTurn;
  if (canRemember()) {
    const selected = await discs.pick(mode);
    if (selected && turn === discTurn) await openChoice(selected);
  } else {
    const files = await input(mode === "iso-file" ? ".iso,.xiso" : "", mode !== "iso-file");
    if (turn !== discTurn || !files.length) return;
    if (mode === "iso-file") await openFiles(files, nameOf(files));
    else {
      const selected = await plainFolder(files);
      if (turn === discTurn) await openChoice(selected);
    }
  }
}

async function request(kind: string, text: string, bytes?: Uint8Array) {
  switch (kind) {
    case "pickDisc":
      await choosePlace("iso-file");
      break;
    case "pickFolder":
      await choosePlace("game-directory");
      break;
    case "pickIsoFolder":
      await choosePlace("iso-directory");
      break;
    case "pickMap": {
      const turn = ++discTurn;
      const files = await input(".map", false);
      if (turn === discTurn) await openFiles(files, nameOf(files));
      break;
    }
    case "forgetDiscPlace":
      await discs.forget();
      if (kept?.source === "handle") setChoice(null);
      break;
    case "continue":
    case "selectDiscIso": {
      if (!kept || opening) return;
      const turn = ++discTurn;
      const selected = await discs.load(kept, kind === "selectDiscIso" ? text : undefined);
      if (turn === discTurn) {
        if (selected) await openChoice(selected);
        else setChoice(null);
      }
      break;
    }
    case "keepDisc":
      await storage.keep(showStorage);
      break;
    case "cancelDiscCopy":
      storage.cancel();
      break;
    case "removeDiscCopy":
      await storage.remove(showStorage);
      break;
    case "stopRead":
      readAbort?.abort();
      break;
    case "openMap": {
      const map = JSON.parse(text) as MapAsk;
      await read(fileName(map.path), (signal) => openMap(map, bytes ?? new Uint8Array(), signal)).catch(openFailed);
      break;
    }
    case "openScenario":
      await openScenario().catch(openFailed);
      break;
    case "readBytes":
      await readBytes(JSON.parse(text) as BytesAsk);
      break;
    case "pickMaterial":
      for (const file of await input(".h2shader", false)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickScript":
      for (const file of (await input(".rules", false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickPicture":
      for (const file of (await input(".png,.jpg,.jpeg,.tga,.psd,.dds", false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickSound":
      for (const file of await input(".wav,.flac", false)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickClip":
      for (const file of (await input(".glb,.gltf", false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickMesh":
      for (const file of (await input(".glb,.gltf,.obj", false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickLevelMesh": {
      const [file] = await input(".glb,.gltf,.obj", false);
      if (file) push({ kind: "levelMesh", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    }
    case "pickText":
      for (const file of (await input(text, false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "pickPackage":
      for (const file of (await input(".h2pkg", false)).slice(0, 1)) push({ kind: "file", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
      break;
    case "cut":
      await cut(text);
      break;
    case "stopCut":
      stopCut();
      break;
    case "build":
      await buildMap(JSON.parse(text) as BuildAsk, bytes);
      break;
    case "stopBuild":
      stopBuild();
      break;
    case "pack":
      await pack(JSON.parse(text) as PackAsk, bytes);
      break;
    case "stopPack":
      stopPackage();
      break;
    case "packedLevel":
      download(builtLevel(text), `${text}.map`);
      break;
    case "xbox":
      await xbox(JSON.parse(text) as XboxAsk, bytes);
      break;
    case "stopXbox":
      stopXbox();
      break;
    case "saveXbox":
      download(xboxFile(), text);
      break;
    case "filmStart":
      startFilm(JSON.parse(text) as FilmAsk, bytes, (what) => push({ kind: "film", ...what }));
      break;
    case "filmFrame":
      filmFrame(Number(text), bytes ?? new Uint8Array());
      break;
    case "filmEnd":
      endFilm();
      break;
    case "filmStop":
      stopFilm();
      break;
    case "filmPlay":
      playFilm(filmFile(text));
      break;
    case "filmDownload":
      download(filmFile(text), text);
      break;
    case "bodyCameras":
      heard(await cameras());
      break;
    case "bodyPick": {
      const [file] = await input(".mp4,.mov,.m4v", false);
      if (file) takeVideo(file);
      break;
    }
    case "bodyStart":
      await startBody(JSON.parse(text) as BodyAsk, heard);
      break;
    case "bodyTook":
      tookBody();
      break;
    case "bodyStop":
      stopBody();
      break;
    case "live":
      await askLive(text, bytes ?? new Uint8Array());
      break;
    case "signIn":
      if (!window.open(SIGN_IN, "_blank")) throw new Error("The browser did not open a tab for the sign-in. Allow pop-ups for this site, or open the dashboard yourself.");
      break;
    case "forgetMade":
      await forget(text);
      break;
    case "lists":
      await lists(text === "read").catch((e) => {
        const why = (e as Error).message ?? String(e);
        push({ kind: "lists", missing: maps.length, of: maps.length, failed: [why] });
      });
      break;
    case "stopLists":
      stopLists();
      break;
    case "download":
      download(new Blob([(bytes ?? new Uint8Array()).slice()]), text);
      break;
    case "beforeLeaving":
      saveQuestion(text === "true");
      break;
    case "workspace":
      if (bytes) nextWorkspace = bytes.slice();
      break;
    case "workspaceRestored":
      if (restorationStarted !== undefined) {
        performance.measure("Studio workspace restore", { start: restorationStarted, end: performance.now() });
        restorationStarted = undefined;
      }
      restoringWorkspace = null;
      restoreFailures = 0;
      try {
        sessionStorage.removeItem(FAILED_RESTORES);
      } catch {
        // The workspace can still reopen from IndexedDB.
      }
      break;
    case "workspaceCrashed":
      try {
        sessionStorage.setItem(LAST_CRASH, "true");
        if (restoringWorkspace) {
          sessionStorage.setItem(FAILED_RESTORES, JSON.stringify([restoringWorkspace, restoreFailures + 1]));
        }
      } catch {
        // Crash markers need tab storage.
      }
      break;
    case "keep":
      await keep(text, bytes ?? new Uint8Array());
      break;
    case "drop":
      await keep(text, null);
      break;
    case "save":
      await save(text, bytes ?? new Uint8Array());
      break;
    case "exportStructure":
      await read("structure for export", (signal) => exportStructure(JSON.parse(text) as StructureAsk, bytes ?? new Uint8Array(), signal));
      break;
    case "patch":
      await patch(text, bytes ?? new Uint8Array());
      break;
    case "sum":
      await sum();
      break;
    default:
      throw new Error(`Studio asked for ${kind}, which this page does not do.`);
  }
}

/** Hand Studio the visitor's own files that were dropped. */
async function dropOwn(files: File[]) {
  for (const file of files) push({ kind: "dropped", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
}

/** Drops on the window: a disc image, .map files, sounds, pictures, clips, models, packages or game variants. */
function listenForDrops(target: EventTarget) {
  target.addEventListener("dragover", (e) => {
    e.preventDefault();
    (e as DragEvent).dataTransfer!.dropEffect = "copy";
  });
  target.addEventListener("drop", (e) => {
    e.preventDefault();
    const turn = ++discTurn;
    void droppedFiles((e as DragEvent).dataTransfer).then(async ({ files, handle }) => {
      if (turn !== discTurn || opening || !files.length) return;
      const selected = await discs.drop(handle, files);
      if (turn !== discTurn) return;
      if (selected) {
        await openChoice(selected);
        return;
      }
      if (hasFolderPaths(files)) {
        const folder = await plainFolder(files);
        if (turn === discTurn) await openChoice(folder);
        return;
      }
      const video = droppedVideo(files);
      if (video) return takeVideo(video);
      const own = droppedOwn(files);
      if (own.length > 0) {
        await dropOwn(own);
        return;
      }
      const r = routeDrop(files);
      if ("why" in r) push({ kind: "failed", why: r.why });
      else await openFiles(r.files, nameOf(r.files));
    }).catch(fail);
  });
}

export interface StudioHost {
  take(): HostEvent[];
  request(kind: string, text: string, bytes?: Uint8Array): void;
}

/** Install the host for Studio, before its module starts. */
export function install(canvas: HTMLElement) {
  const host: StudioHost = {
    take() {
      const out = queue;
      queue = [];
      return out;
    },
    request(kind, text, bytes) {
      request(kind, text, bytes).catch(fail);
    },
  };
  (globalThis as unknown as { h2rStudioHost: StudioHost }).h2rStudioHost = host;
  listenForDrops(canvas);
  onSignIn(() => push({ kind: "live", state: "changed" }));
  window.addEventListener("pagehide", () => {
    if (!nextWorkspace) return;
    try {
      sessionStorage.setItem(SESSION_FILE, new TextDecoder().decode(nextWorkspace));
    } catch {
      // IndexedDB already holds the last completed checkpoint.
    }
  });
  void restoreStudio(discTurn);
  discs.onChange(() => { void refreshStorage(); });
  void refreshStorage();
}

async function restoreStudio(turn: number) {
  const files = await keptFiles().catch((error: unknown) => { fail(error); return []; });
  let workspace = files.find((file) => file.path === SESSION_FILE)?.bytes;
  try {
    const last = sessionStorage.getItem(SESSION_FILE);
    if (last !== null) workspace = new TextEncoder().encode(last);
    sessionStorage.removeItem(SESSION_FILE);
  } catch {
    // Use the IndexedDB checkpoint when the tab has no session storage.
  }
  for (const file of files) {
    if (file.path !== SESSION_FILE) push({ kind: "kept", ...file });
  }
  try {
    if (sessionStorage.getItem(LAST_CRASH) === "true") {
      push({ kind: "discNote", text: "The previous workspace stopped unexpectedly" });
      sessionStorage.removeItem(LAST_CRASH);
    }
    if (workspace) {
      // The envelope's decimal checksum is a string here so JS never
      // rounds the u64 that checks the payload in Studio.
      restoringWorkspace = /"checksum":(\d+)/.exec(new TextDecoder().decode(workspace))?.[1] ?? null;
      const previous: unknown = JSON.parse(sessionStorage.getItem(FAILED_RESTORES) ?? "null");
      if (Array.isArray(previous) && restoringWorkspace && previous[0] === restoringWorkspace) {
        restoreFailures = previous[1] === 1 ? 1 : previous[1] === 2 ? 2 : 0;
      }
    }
  } catch {
    // Restore works without a tab crash marker when storage is disabled.
  }
  if (restoreFailures >= 2) {
    restoringWorkspace = null;
    push({ kind: "discNote", text: "The same workspace stopped twice while opening. Started with a clean workspace" });
  } else if (workspace) {
    restorationStarted = performance.now();
    push({ kind: "kept", path: SESSION_FILE, bytes: workspace });
  }
  try {
    if (turn === discTurn) await startDisc(restoreFailures < 2);
  } catch (error) {
    fail(error);
  } finally {
    push({ kind: "startupFinished" });
  }
}
