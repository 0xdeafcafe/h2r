// The camera, or a video in place of it, for motion capture
// (docs/apps/studio-web/web-editor.md, "A person in front of the camera").
// A camera is opened when Studio asks for it, which only a person's press
// does, and let go when Studio stops. Its pictures go to bodyWorker.ts and to
// the page, one at a time, and none is kept here.

export type BodyHeard =
  | { state: "cameras"; list: string }
  | { state: "picked"; name: string }
  | { state: "seen"; turn: number; time: number; width: number; height: number; pixels: Uint8Array; points: Float32Array | null }
  | { state: "ended"; turn: number }
  | { state: "failed"; turn: number; why: string };

/** What a page starts: a camera by its id ("" for the browser's own choice),
 * or the video that was picked last. */
export type BodyAsk = { turn: number; camera: string } | { turn: number; video: string };

/** The pictures of a second of a video that are looked at. */
const RATE = 30;

let worker: Worker | null = null;
let runs: { turn: number; stop: () => void } | null = null;
/** What waits for the worker, by the number it was asked with. */
const waits = new Map<number, (what: MessageEvent["data"]) => void>();
let asked = 0;
let picked: File | null = null;
/** Studio took the last picture: another may come. */
let taken: (() => void) | null = null;

/** The video a person picked or dropped, until another is. */
export const keepVideo = (file: File) => { picked = file; };

/** The cameras as the browser names them. It names none before a camera was
 * allowed, so then there is one: whichever it chooses. */
export function camerasOf(devices: { kind: string; deviceId: string; label: string }[]): { id: string; name: string }[] {
  const all = devices.filter((d) => d.kind === "videoinput");
  if (all.length === 0) return [];
  const named = all.filter((d) => d.deviceId && d.label);
  return named.length > 0 ? named.map((d) => ({ id: d.deviceId, name: d.label })) : [{ id: "", name: "Your camera" }];
}

/** The cameras there are: `on`, the one that runs, before the others. */
export async function cameras(on = ""): Promise<BodyHeard> {
  const devices = navigator.mediaDevices ? await navigator.mediaDevices.enumerateDevices() : [];
  const all = camerasOf(devices);
  return { state: "cameras", list: JSON.stringify([...all.filter((c) => c.id === on), ...all.filter((c) => c.id !== on)]) };
}

/** Why the browser gave no camera, in words. */
export function refusal(name: string, message: string): string {
  if (name === "NotAllowedError") return "The browser did not allow the camera. Allow it for this site, beside the address, then try again";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "That camera is not there now. Press Refresh";
  if (name === "NotReadableError") return "The camera is used by another program. Close that, then try again";
  return `The camera did not start: ${message}`;
}

/** What the worker makes of `what`. */
function work(what: object, give: Transferable[] = []): Promise<MessageEvent["data"]> {
  if (!worker) {
    const made = new Worker(new URL("./bodyWorker.ts", import.meta.url), { type: "module" });
    made.onmessage = ({ data }) => {
      waits.get(data.n)?.(data);
      waits.delete(data.n);
    };
    made.onerror = (e) => {
      made.terminate();
      worker = null;
      for (const tell of waits.values()) tell({ kind: "failed", why: e.message || "What finds a person stopped" });
      waits.clear();
    };
    worker = made;
  }
  const to = worker;
  return new Promise((ok) => {
    waits.set(++asked, ok);
    to.postMessage({ ...what, n: asked }, give);
  });
}

/** The person in one picture. */
const find = (picture: ImageBitmap, time: number) => work({ picture, time }, [picture]);

const once = (on: EventTarget, name: string) =>
  new Promise<void>((ok, no) => {
    on.addEventListener(name, () => ok(), { once: true });
    on.addEventListener("error", () => no(new Error("The browser cannot play that video. An MP4 with H.264 is safest")), { once: true });
  });

export function stopBody() {
  runs?.stop();
  runs = null;
}

/** Studio took what it was given. */
export function tookBody() {
  taken?.();
  taken = null;
}

export async function startBody(ask: BodyAsk, heard: (what: BodyHeard) => void) {
  stopBody();
  const video = document.createElement("video");
  video.muted = true;
  video.playsInline = true;
  let stream: MediaStream | null = null;
  let url = "";
  let on = true;
  // Nobody is filmed by a tab they do not see.
  const hidden = () => {
    if (!document.hidden || !stream) return;
    stopBody();
    heard({ state: "failed", turn: ask.turn, why: "The camera is off: this tab was not in front" });
  };
  document.addEventListener("visibilitychange", hidden);
  const stop = () => {
    on = false;
    document.removeEventListener("visibilitychange", hidden);
    stream?.getTracks().forEach((track) => track.stop());
    video.srcObject = null;
    if (url) URL.revokeObjectURL(url);
    tookBody();
  };
  runs = { turn: ask.turn, stop };
  try {
    if ("camera" in ask) {
      if (!navigator.mediaDevices) throw new Error("This browser gives a page no camera. Open the site over https");
      const which = ask.camera ? { deviceId: { exact: ask.camera } } : { facingMode: "user" };
      const got = await navigator.mediaDevices.getUserMedia({ audio: false, video: { ...which, width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: RATE } } }).catch((e: DOMException) => {
        throw new Error(refusal(e.name, e.message));
      });
      // It was turned off while the person was asked.
      if (!on) return got.getTracks().forEach((track) => track.stop());
      stream = got;
      video.srcObject = got;
      got.getVideoTracks()[0]?.addEventListener("ended", () => { if (on) { stopBody(); heard({ state: "ended", turn: ask.turn }); } });
      await video.play();
      heard(await cameras(got.getVideoTracks()[0]?.getSettings().deviceId));
    } else {
      if (!picked) throw new Error("Pick the video again: this tab has it no more");
      url = URL.createObjectURL(picked);
      video.preload = "auto";
      video.src = url;
      await once(video, "loadeddata");
    }
    const up = await work({ open: true });
    if (!on) return;
    if (up.kind === "failed") throw new Error(up.why);
    const began = performance.now();
    for (let n = 0; on; n++) {
      let time = (performance.now() - began) / 1000;
      if (!stream) {
        time = n / RATE;
        if (time >= video.duration) break;
        const there = once(video, "seeked");
        video.currentTime = time;
        await there;
      }
      const seen = await find(await createImageBitmap(video), time);
      if (!on) return;
      if (seen.kind === "failed") throw new Error(seen.why);
      const next = new Promise<void>((ok) => { taken = ok; });
      heard({ state: "seen", turn: ask.turn, time, width: seen.width, height: seen.height, pixels: seen.pixels, points: seen.points });
      await next;
      // A camera has no newer picture before the next frame of the page.
      if (stream) await new Promise((ok) => requestAnimationFrame(ok));
    }
    if (!on) return;
    stopBody();
    heard({ state: "ended", turn: ask.turn });
  } catch (e) {
    if (!on) return;
    stopBody();
    heard({ state: "failed", turn: ask.turn, why: (e as Error | null)?.message ?? String(e) });
  }
}
