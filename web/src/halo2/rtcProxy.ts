// A WebRTC link as the game worker sees it (crates/runtime/web-runtime/src/net.rs,
// `net_rtc_open`): one more page socket in liveNet.ts's map. A worker has no
// RTCPeerConnection, so the page owns the connection (rtcPage.ts) and this
// proxy relays to it: what the runtime sends goes to the page as an
// `RtcToPage`, and what the page answers (`RtcToWorker`) comes back through
// the proxy's handlers, between steps, as a WebSocket's events do.
//
// Over the link a text is one JSON signalling object and a binary is one
// game datagram (its first byte the channel).

import type { SocketLike } from "./liveNet";

/** Who makes the offer: the page creates the data channel and offers, or waits for the remote offer and answers. */
export type RtcRole = "offer" | "answer";

/** The worker to the page: open a connection, a signalling text, a datagram (its buffer transferred), or close. */
export type RtcToPage =
  | { id: number; op: "open"; role: RtcRole; ice: string[] }
  | { id: number; op: "text"; text: string }
  | { id: number; op: "data"; data: ArrayBuffer }
  | { id: number; op: "close" };

/** The page to the worker: the local peer's signalling text, a datagram from the channel, or the connection gone. */
export type RtcToWorker =
  | { id: number; op: "text"; text: string }
  | { id: number; op: "data"; data: ArrayBuffer }
  | { id: number; op: "closed" };

/** Posts one message to the page, with the buffers it hands over. */
export type RtcPost = (msg: RtcToPage, transfer: Transferable[]) => void;

/** What `net_rtc_open` reads: `{"role":"offer"|"answer","ice":[...]}`. Null when it isn't that. */
export function parseRtcOpen(text: string): { role: RtcRole; ice: string[] } | null {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return null;
  }
  if (!v || typeof v !== "object") return null;
  const { role, ice } = v as { role?: unknown; ice?: unknown };
  if (role !== "offer" && role !== "answer") return null;
  const urls = Array.isArray(ice) ? ice.filter((u): u is string => typeof u === "string") : [];
  return { role, ice: urls };
}

const OPEN = 1;
const CLOSED = 3;
/** `CloseEvent.code` with no status: closePayload sends it as 0. */
const NO_STATUS = 1005;

/** The proxy socket for link `id`: open from the start (the page side exists
 * once the open is posted), its `onopen` fired in a microtask so its
 * handlers are attached first. */
export class RtcSocket implements SocketLike {
  binaryType = "arraybuffer";
  readyState = OPEN;
  onopen: ((e: unknown) => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onerror: ((e: unknown) => void) | null = null;
  onclose: ((e: { code: number; reason: string }) => void) | null = null;

  constructor(
    readonly id: number,
    private readonly post: RtcPost,
    role: RtcRole,
    ice: string[],
  ) {
    post({ id, op: "open", role, ice }, []);
    queueMicrotask(() => {
      if (this.readyState === OPEN) this.onopen?.({});
    });
  }

  send(data: string | Uint8Array): void {
    if (this.readyState !== OPEN) return;
    if (typeof data === "string") {
      this.post({ id: this.id, op: "text", text: data }, []);
      return;
    }
    // A buffer of exactly these bytes, handed over whole.
    const own = data.byteOffset === 0 && data.byteLength === data.buffer.byteLength && data.buffer instanceof ArrayBuffer ? data.buffer : data.slice().buffer;
    this.post({ id: this.id, op: "data", data: own as ArrayBuffer }, [own as ArrayBuffer]);
  }

  close(): void {
    if (this.readyState === CLOSED) return;
    this.readyState = CLOSED;
    this.post({ id: this.id, op: "close" }, []);
  }

  /** One message from the page, to the handlers. */
  fromPage(msg: RtcToWorker): void {
    if (this.readyState === CLOSED) return;
    if (msg.op === "text") this.onmessage?.({ data: msg.text });
    else if (msg.op === "data") this.onmessage?.({ data: msg.data });
    else {
      this.readyState = CLOSED;
      this.onclose?.({ code: NO_STATUS, reason: "the connection closed" });
    }
  }
}
