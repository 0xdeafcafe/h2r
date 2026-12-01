// The page's half of a WebRTC link (the worker's half is ./rtcProxy.ts): a
// dedicated worker has no RTCPeerConnection, so the page holds one per link
// and relays between it and the game worker.
//
// - A text from the worker is one signalling object from the remote peer
//   (`offer`, `answer`, `candidate`, `bye`), relayed from Live by the
//   runtime (crates/runtime/web-runtime/src/net.rs). The page answers with
//   its own `offer`/`answer`/`candidate`, `{"kind":"open"}` when the data
//   channel opens and `{"kind":"closed"}` when the connection is gone.
// - A binary either way is one game datagram over the data channel "h2",
//   unordered with no retransmits: UDP's semantics, so a send before the
//   channel opens is dropped.
//
// The connection and the poster come in as `RtcDeps`, so this runs without
// a browser in its tests.

import type { RtcRole, RtcToPage, RtcToWorker } from "./rtcProxy";

export interface SessionDescription {
  type: string;
  sdp?: string;
}

export interface CandidateInit {
  candidate: string;
  sdpMid?: string | null;
  sdpMLineIndex?: number | null;
}

/** The parts of RTCDataChannel the page uses. */
export interface ChannelLike {
  binaryType: string;
  readonly readyState: string;
  send(data: ArrayBuffer): void;
  close(): void;
  onopen: ((e: unknown) => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onclose: ((e: unknown) => void) | null;
}

/** The parts of RTCPeerConnection the page uses. */
export interface PeerLike {
  readonly connectionState: string;
  readonly localDescription: SessionDescription | null;
  createDataChannel(label: string, options: { ordered: boolean; maxRetransmits: number }): ChannelLike;
  createOffer(): Promise<SessionDescription>;
  createAnswer(): Promise<SessionDescription>;
  setLocalDescription(d: SessionDescription): Promise<void>;
  setRemoteDescription(d: SessionDescription): Promise<void>;
  addIceCandidate(c: CandidateInit): Promise<void>;
  close(): void;
  onicecandidate: ((e: { candidate: { candidate: string; sdpMid: string | null } | null }) => void) | null;
  ondatachannel: ((e: { channel: ChannelLike }) => void) | null;
  onconnectionstatechange: ((e: unknown) => void) | null;
}

export interface RtcDeps {
  peer: (config: { iceServers: { urls: string[] }[] }) => PeerLike;
  /** To the game worker, with the buffers handed over. */
  post: (msg: RtcToWorker, transfer: Transferable[]) => void;
  log?: (text: string) => void;
}

/** One signalling object over the link. */
export type Signal =
  | { kind: "offer"; sdp: string }
  | { kind: "answer"; sdp: string }
  | { kind: "candidate"; candidate: string; mid?: string }
  | { kind: "bye" }
  | { kind: "open" }
  | { kind: "closed" };

interface Link {
  id: number;
  role: RtcRole;
  pc: PeerLike;
  channel: ChannelLike | null;
  /** The remote description is set: candidates go straight in. */
  remote: boolean;
  /** Remote candidates that came before the remote description. */
  early: CandidateInit[];
  /** The signalling steps, one after another. */
  chain: Promise<void>;
  done: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The page's links by the runtime's socket ids. `handle` takes each of the
 * worker's messages; `closeAll` drops every link (the worker is gone). */
export function rtcPage(deps: RtcDeps) {
  const links = new Map<number, Link>();

  const text = (link: Link, s: Signal) => {
    if (!link.done) deps.post({ id: link.id, op: "text", text: JSON.stringify(s) }, []);
  };

  /** The connection and channel shut, silently. */
  const drop = (link: Link) => {
    link.done = true;
    links.delete(link.id);
    const { pc, channel } = link;
    pc.onicecandidate = pc.ondatachannel = pc.onconnectionstatechange = null;
    if (channel) {
      channel.onopen = channel.onmessage = channel.onclose = null;
      try {
        channel.close();
      } catch {
        // Already closed.
      }
    }
    try {
      pc.close();
    } catch {
      // Already closed.
    }
  };

  /** The link is gone for good: the worker hears `closed` (text and op), then it is dropped. */
  const finish = (link: Link, why: string) => {
    if (link.done) return;
    deps.log?.(`WebRTC link ${link.id}: ${why}`);
    text(link, { kind: "closed" });
    deps.post({ id: link.id, op: "closed" }, []);
    drop(link);
  };

  /** Run `step` after the link's earlier steps; a failure ends the link. */
  const then = (link: Link, what: string, step: () => Promise<void>) => {
    link.chain = link.chain
      .then(() => (link.done ? undefined : step()))
      .catch((e) => finish(link, `${what} failed: ${message(e)}`));
  };

  const addCandidate = (link: Link, c: CandidateInit) => {
    // A candidate the browser won't take is skipped; others may still connect.
    link.pc.addIceCandidate(c).catch((e) => deps.log?.(`WebRTC link ${link.id}: a candidate was refused: ${message(e)}`));
  };

  const remote = async (link: Link, d: SessionDescription) => {
    await link.pc.setRemoteDescription(d);
    link.remote = true;
    for (const c of link.early.splice(0)) addCandidate(link, c);
  };

  const wire = (link: Link, ch: ChannelLike) => {
    link.channel = ch;
    ch.binaryType = "arraybuffer";
    ch.onopen = () => text(link, { kind: "open" });
    ch.onmessage = (e) => {
      if (link.done || !(e.data instanceof ArrayBuffer)) return;
      deps.post({ id: link.id, op: "data", data: e.data }, [e.data]);
    };
    ch.onclose = () => finish(link, "the data channel closed");
  };

  const open = (id: number, role: RtcRole, ice: string[]) => {
    const old = links.get(id);
    if (old) drop(old);
    let pc: PeerLike;
    try {
      pc = deps.peer({ iceServers: ice.length ? [{ urls: ice }] : [] });
    } catch (e) {
      deps.log?.(`WebRTC link ${id}: no connection: ${message(e)}`);
      deps.post({ id, op: "text", text: JSON.stringify({ kind: "closed" } satisfies Signal) }, []);
      deps.post({ id, op: "closed" }, []);
      return;
    }
    const link: Link = { id, role, pc, channel: null, remote: false, early: [], chain: Promise.resolve(), done: false };
    links.set(id, link);
    pc.onicecandidate = (e) => {
      // A null candidate is the end of gathering: nothing to send.
      if (!e.candidate || !e.candidate.candidate) return;
      const mid = e.candidate.sdpMid;
      text(link, mid != null ? { kind: "candidate", candidate: e.candidate.candidate, mid } : { kind: "candidate", candidate: e.candidate.candidate });
    };
    pc.onconnectionstatechange = () => {
      const state = pc.connectionState;
      if (state === "failed" || state === "closed") finish(link, `the connection ${state}`);
    };
    if (role === "offer") {
      wire(link, pc.createDataChannel("h2", { ordered: false, maxRetransmits: 0 }));
      then(link, "the offer", async () => {
        const offer = await pc.createOffer();
        await pc.setLocalDescription(offer);
        text(link, { kind: "offer", sdp: pc.localDescription?.sdp ?? offer.sdp ?? "" });
      });
    } else {
      pc.ondatachannel = (e) => wire(link, e.channel);
    }
  };

  const signal = (link: Link, raw: string) => {
    let s: Signal;
    try {
      s = JSON.parse(raw) as Signal;
    } catch {
      deps.log?.(`WebRTC link ${link.id}: a signal that isn't JSON`);
      return;
    }
    switch (s.kind) {
      case "offer":
        if (link.role !== "answer") return;
        then(link, "the answer", async () => {
          await remote(link, { type: "offer", sdp: s.sdp });
          const answer = await link.pc.createAnswer();
          await link.pc.setLocalDescription(answer);
          text(link, { kind: "answer", sdp: link.pc.localDescription?.sdp ?? answer.sdp ?? "" });
        });
        return;
      case "answer":
        if (link.role !== "offer") return;
        then(link, "the remote answer", () => remote(link, { type: "answer", sdp: s.sdp }));
        return;
      case "candidate": {
        if (typeof s.candidate !== "string" || !s.candidate) return;
        // Without a mid the candidate is the first (only) media section's.
        const c: CandidateInit = typeof s.mid === "string" ? { candidate: s.candidate, sdpMid: s.mid } : { candidate: s.candidate, sdpMLineIndex: 0 };
        if (link.remote) addCandidate(link, c);
        else link.early.push(c);
        return;
      }
      case "bye":
        drop(link);
        return;
      default:
        return;
    }
  };

  return {
    /** One message from the game worker (GameReply `rtc`). */
    handle(msg: RtcToPage): void {
      if (msg.op === "open") {
        open(msg.id, msg.role, msg.ice);
        return;
      }
      const link = links.get(msg.id);
      if (!link) return;
      if (msg.op === "text") signal(link, msg.text);
      else if (msg.op === "data") {
        // UDP: a datagram before the channel opens is lost.
        if (link.channel?.readyState === "open") link.channel.send(msg.data);
      } else drop(link);
    },
    closeAll(): void {
      for (const link of [...links.values()]) drop(link);
    },
    /** How many links are up (for tests). */
    get size(): number {
      return links.size;
    },
  };
}
