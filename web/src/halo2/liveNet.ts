/// <reference lib="webworker" />
// The web runtime's network imports (crates/runtime/web-runtime/src/net.rs;
// docs/runtime/web-runtime/web-runtime.md, "The network"): what every Live client in the
// browser sends its bytes through. The game worker spreads them into its
// `h2rt` object.
//
// - `net_http` sends one request with a synchronous XMLHttpRequest (a worker
//   may), keeps the answer and returns its length; `net_http_take` copies it
//   into the runtime's memory. The runtime is inside a step, waiting.
// - `net_ws_open`, `net_ws_send` and `net_ws_close` hold the WebSockets by
//   the runtime's ids. A socket's events reach the runtime between steps
//   (they only fire while no step runs) through `h2rt_net_event`, which
//   queues them for the clients' `try_recv`.
// - `net_rtc_open` opens a WebRTC link (./rtcProxy.ts) under a socket id:
//   the page owns the RTCPeerConnection (./rtcPage.ts) and the proxy relays
//   to it, so `net_ws_send` and `net_ws_close` work on it unchanged. What
//   the page answers comes in through `rtcFromPage`, between steps.
//
// The wire is net.rs's, little-endian: a string or byte block is a u32
// length and its bytes.

import type { GameReply } from "./liftedRun";
import { parseRtcOpen, RtcSocket, type RtcPost, type RtcToWorker } from "./rtcProxy";

export const EVENT_OPEN = 0;
export const EVENT_BINARY = 1;
export const EVENT_TEXT = 2;
export const EVENT_CLOSE = 3;
export const EVENT_ERROR = 4;

/** What the network needs of the runtime: its memory, its allocator and the event entry. */
export interface NetRuntime {
  memory: WebAssembly.Memory;
  h2rt_alloc(len: number): number;
  h2rt_free(ptr: number, len: number): void;
  h2rt_net_event?(id: number, kind: number, ptr: number, len: number): number;
}

export interface NetRequest {
  method: string;
  url: string;
  headers: [string, string][];
  /** Milliseconds; 0 for no limit. */
  timeoutMs: number;
  body: Uint8Array;
}

export type NetAnswer =
  | { ok: true; status: number; statusText: string; url: string; headers: [string, string][]; body: Uint8Array }
  | { ok: false; error: string };

/** The parts of XMLHttpRequest the network uses. */
export interface XhrLike {
  open(method: string, url: string, async: boolean): void;
  setRequestHeader(name: string, value: string): void;
  send(body?: Uint8Array | null): void;
  getAllResponseHeaders(): string;
  responseType: string;
  timeout: number;
  readonly status: number;
  readonly statusText: string;
  readonly responseURL: string;
  readonly response: unknown;
}

/** The parts of WebSocket the network uses. */
export interface SocketLike {
  binaryType: string;
  readonly readyState: number;
  send(data: string | Uint8Array): void;
  close(code?: number, reason?: string): void;
  onopen: ((e: unknown) => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onerror: ((e: unknown) => void) | null;
  onclose: ((e: { code: number; reason: string }) => void) | null;
}

export interface NetDeps {
  xhr: () => XhrLike;
  socket: (url: string) => SocketLike;
  /** Posts a WebRTC link's message to the page (./rtcProxy.ts); without it `net_rtc_open` refuses. */
  rtc?: RtcPost;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const OPEN = 1;
/** `CloseEvent.code` when the close frame had no status. */
const NO_STATUS = 1005;

/** Reads net.rs's request off the wire. */
export function decodeRequest(bytes: Uint8Array): NetRequest {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 0;
  const u32 = () => {
    const v = view.getUint32(at, true);
    at += 4;
    return v;
  };
  const block = () => {
    const len = u32();
    if (at + len > bytes.length) throw new Error("the runtime's request is cut short");
    const b = bytes.subarray(at, at + len);
    at += len;
    return b;
  };
  const str = () => decoder.decode(block());
  const method = str();
  const url = str();
  const headers: [string, string][] = [];
  for (let n = u32(); n > 0; n--) headers.push([str(), str()]);
  const timeoutMs = u32();
  const body = block();
  return { method, url, headers, timeoutMs, body };
}

/** Puts an answer on net.rs's wire. */
export function encodeAnswer(a: NetAnswer): Uint8Array {
  const parts: Uint8Array[] = [];
  const u32 = (v: number) => {
    const b = new Uint8Array(4);
    new DataView(b.buffer).setUint32(0, v >>> 0, true);
    parts.push(b);
  };
  const block = (b: Uint8Array) => {
    u32(b.length);
    parts.push(b);
  };
  const str = (s: string) => block(encoder.encode(s));
  if (!a.ok) {
    u32(0);
    str(a.error);
  } else {
    u32(1);
    u32(a.status);
    str(a.statusText);
    str(a.url);
    u32(a.headers.length);
    for (const [n, v] of a.headers) {
      str(n);
      str(v);
    }
    block(a.body);
  }
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** `getAllResponseHeaders()` as name and value pairs, in order. */
export function parseHeaders(all: string): [string, string][] {
  return all
    .split(/\r?\n/)
    .map((line) => {
      const colon = line.indexOf(":");
      return colon > 0 ? ([line.slice(0, colon).trim(), line.slice(colon + 1).trim()] as [string, string]) : null;
    })
    .filter((h): h is [string, string] => h !== null);
}

/** A close event's payload: the code (0 for none) and the reason. */
export function closePayload(code: number, reason: string): Uint8Array {
  const text = encoder.encode(reason);
  const out = new Uint8Array(2 + text.length);
  new DataView(out.buffer).setUint16(0, code === NO_STATUS ? 0 : code & 0xffff, true);
  out.set(text, 2);
  return out;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** One request, answered whole: the worker's synchronous XMLHttpRequest.
 *  It follows redirects itself; headers a browser keeps for itself are
 *  dropped. */
export function sendRequest(q: NetRequest, make: () => XhrLike): NetAnswer {
  const x = make();
  try {
    x.open(q.method, q.url, false);
    x.responseType = "arraybuffer";
    if (q.timeoutMs > 0) x.timeout = q.timeoutMs;
    for (const [n, v] of q.headers) {
      try {
        x.setRequestHeader(n, v);
      } catch {
        // A header the browser sets itself (Content-Length, Host).
      }
    }
    x.send(q.body.length ? q.body.slice() : null);
  } catch (e) {
    return { ok: false, error: `${q.method} ${q.url}: ${message(e)}` };
  }
  if (x.status === 0) return { ok: false, error: `${q.method} ${q.url}: no answer` };
  const body = x.response instanceof ArrayBuffer ? new Uint8Array(x.response) : new Uint8Array(0);
  return { ok: true, status: x.status, statusText: x.statusText, url: x.responseURL || q.url, headers: parseHeaders(x.getAllResponseHeaders()), body };
}

const browserDeps: NetDeps = {
  xhr: () => new XMLHttpRequest() as unknown as XhrLike,
  socket: (url) => new WebSocket(url) as unknown as SocketLike,
  rtc: (msg, transfer) => self.postMessage({ kind: "rtc", msg } satisfies GameReply, transfer),
};

/** The `net_*` imports over `runtime` (null until it has loaded). */
export function liveNet(runtime: () => NetRuntime | null, deps: NetDeps = browserDeps) {
  let answer: Uint8Array = new Uint8Array(0);
  const sockets = new Map<number, SocketLike>();
  const at = (ptr: number, len: number) => new Uint8Array(runtime()!.memory.buffer, ptr >>> 0, len >>> 0);

  /** Hand the runtime one event for socket `id`. */
  const deliver = (id: number, kind: number, payload: Uint8Array) => {
    const m = runtime();
    if (!m?.h2rt_net_event) return;
    if (!payload.length) {
      m.h2rt_net_event(id, kind, 0, 0);
      return;
    }
    const p = m.h2rt_alloc(payload.length);
    // After the allocation: it may have grown the memory.
    new Uint8Array(m.memory.buffer, p >>> 0, payload.length).set(payload);
    m.h2rt_net_event(id, kind, p, payload.length);
    m.h2rt_free(p, payload.length);
  };

  /** Hand socket `id`'s events to the runtime as they come. */
  const wire = (id: number, ws: SocketLike) => {
    ws.onopen = () => deliver(id, EVENT_OPEN, new Uint8Array(0));
    ws.onmessage = (e) => {
      if (typeof e.data === "string") deliver(id, EVENT_TEXT, encoder.encode(e.data));
      else if (e.data instanceof ArrayBuffer) deliver(id, EVENT_BINARY, new Uint8Array(e.data));
    };
    ws.onerror = () => deliver(id, EVENT_ERROR, new Uint8Array(0));
    ws.onclose = (e) => {
      sockets.delete(id);
      deliver(id, EVENT_CLOSE, closePayload(e.code, e.reason));
    };
    sockets.set(id, ws);
  };

  return {
    net_http(ptr: number, len: number): number {
      let q: NetRequest;
      try {
        q = decodeRequest(at(ptr, len).slice());
      } catch (e) {
        answer = encodeAnswer({ ok: false, error: message(e) });
        return answer.length;
      }
      answer = encodeAnswer(sendRequest(q, deps.xhr));
      return answer.length;
    },
    net_http_take(ptr: number, len: number): void {
      at(ptr, Math.min(len, answer.length)).set(answer.subarray(0, len));
      answer = new Uint8Array(0);
    },
    net_ws_open(id: number, ptr: number, len: number): number {
      const url = decoder.decode(at(ptr, len));
      let ws: SocketLike;
      try {
        ws = deps.socket(url);
      } catch {
        return 1;
      }
      ws.binaryType = "arraybuffer";
      wire(id, ws);
      return 0;
    },
    /** A WebRTC link under socket `id`; the bytes are `{"role","ice"}` JSON. */
    net_rtc_open(id: number, ptr: number, len: number): number {
      const open = parseRtcOpen(decoder.decode(at(ptr, len)));
      if (!open || !deps.rtc) return 1;
      let ws: RtcSocket;
      try {
        ws = new RtcSocket(id, deps.rtc, open.role, open.ice);
      } catch {
        return 1;
      }
      wire(id, ws);
      return 0;
    },
    net_ws_send(id: number, kind: number, ptr: number, len: number): number {
      const ws = sockets.get(id);
      if (!ws || ws.readyState !== OPEN) return 1;
      try {
        if (kind === EVENT_TEXT) ws.send(decoder.decode(at(ptr, len)));
        else ws.send(at(ptr, len).slice());
        return 0;
      } catch {
        return 1;
      }
    },
    net_ws_close(id: number): void {
      const ws = sockets.get(id);
      if (!ws) return;
      sockets.delete(id);
      ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null;
      try {
        ws.close(1000);
      } catch {
        // Already closing.
      }
    },
    /** A WebRTC link's message from the page (GameRequest `rtc`): not an import. */
    rtcFromPage(msg: RtcToWorker): void {
      const ws = sockets.get(msg.id);
      if (ws instanceof RtcSocket) ws.fromPage(msg);
    },
  };
}
