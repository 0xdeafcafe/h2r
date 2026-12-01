import { expect, test } from "bun:test";
import { EVENT_BINARY, EVENT_CLOSE, EVENT_OPEN, EVENT_TEXT, liveNet, type NetRuntime, type SocketLike, type XhrLike } from "../../src/halo2/liveNet";
import { rtcPage, type CandidateInit, type ChannelLike, type PeerLike, type SessionDescription } from "../../src/halo2/rtcPage";
import { parseRtcOpen, type RtcToPage, type RtcToWorker } from "../../src/halo2/rtcProxy";

const enc = new TextEncoder();
const dec = new TextDecoder();
/** Every pending promise and microtask run. */
const settle = () => new Promise((r) => setTimeout(r, 0));

class FakeChannel implements ChannelLike {
  binaryType = "blob";
  readyState = "connecting";
  sent: ArrayBuffer[] = [];
  closed = false;
  onopen: ((e: unknown) => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onclose: ((e: unknown) => void) | null = null;
  constructor(
    readonly label: string,
    readonly options?: { ordered: boolean; maxRetransmits: number },
  ) {}
  send(data: ArrayBuffer) {
    this.sent.push(data);
  }
  close() {
    this.closed = true;
  }
  /** The channel opens. */
  open() {
    this.readyState = "open";
    this.onopen?.({});
  }
}

class FakePeer implements PeerLike {
  connectionState = "new";
  localDescription: SessionDescription | null = null;
  remoteDescription: SessionDescription | null = null;
  channels: FakeChannel[] = [];
  added: CandidateInit[] = [];
  closed = false;
  onicecandidate: PeerLike["onicecandidate"] = null;
  ondatachannel: PeerLike["ondatachannel"] = null;
  onconnectionstatechange: PeerLike["onconnectionstatechange"] = null;
  constructor(readonly config: { iceServers: { urls: string[] }[] }) {}
  createDataChannel(label: string, options: { ordered: boolean; maxRetransmits: number }) {
    const c = new FakeChannel(label, options);
    this.channels.push(c);
    return c;
  }
  async createOffer() {
    return { type: "offer", sdp: "v=0 offer" };
  }
  async createAnswer() {
    if (!this.remoteDescription) throw new Error("no remote offer");
    return { type: "answer", sdp: "v=0 answer" };
  }
  async setLocalDescription(d: SessionDescription) {
    this.localDescription = d;
  }
  async setRemoteDescription(d: SessionDescription) {
    this.remoteDescription = d;
  }
  async addIceCandidate(c: CandidateInit) {
    if (!this.remoteDescription) throw new Error("candidate before the remote description");
    this.added.push(c);
  }
  close() {
    this.closed = true;
  }
  state(s: string) {
    this.connectionState = s;
    this.onconnectionstatechange?.({});
  }
}

/** A page with fake connections, and what it posted to the worker. */
function page() {
  const peers: FakePeer[] = [];
  const posted: { msg: RtcToWorker; transfer: Transferable[] }[] = [];
  const rtc = rtcPage({
    peer: (config) => {
      const p = new FakePeer(config);
      peers.push(p);
      return p;
    },
    post: (msg, transfer) => posted.push({ msg, transfer }),
  });
  const texts = () => posted.filter((p) => p.msg.op === "text").map((p) => JSON.parse((p.msg as { text: string }).text));
  const send = (id: number, signal: object) => rtc.handle({ id, op: "text", text: JSON.stringify(signal) });
  return { rtc, peers, posted, texts, send };
}

test("offer role: an unordered, no-retransmit channel h2 and the offer, then the answer and the early candidates", async () => {
  const { rtc, peers, texts, send } = page();
  rtc.handle({ id: 5, op: "open", role: "offer", ice: ["stun:stun.cloudflare.com:3478"] });
  const pc = peers[0]!;
  expect(pc.config).toEqual({ iceServers: [{ urls: ["stun:stun.cloudflare.com:3478"] }] });
  expect(pc.channels.map((c) => [c.label, c.options])).toEqual([["h2", { ordered: false, maxRetransmits: 0 }]]);
  expect(pc.channels[0]!.binaryType).toBe("arraybuffer");
  await settle();
  expect(texts()).toEqual([{ kind: "offer", sdp: "v=0 offer" }]);
  // The remote's candidates before its answer wait for it.
  send(5, { kind: "candidate", candidate: "candidate:1 1 udp 1 1.2.3.4 5 typ host", mid: "0" });
  send(5, { kind: "candidate", candidate: "candidate:2 1 udp 1 1.2.3.4 6 typ host" });
  expect(pc.added).toEqual([]);
  send(5, { kind: "answer", sdp: "v=0 answer" });
  await settle();
  expect(pc.remoteDescription).toEqual({ type: "answer", sdp: "v=0 answer" });
  await settle();
  expect(pc.added).toEqual([
    { candidate: "candidate:1 1 udp 1 1.2.3.4 5 typ host", sdpMid: "0" },
    { candidate: "candidate:2 1 udp 1 1.2.3.4 6 typ host", sdpMLineIndex: 0 },
  ]);
  send(5, { kind: "candidate", candidate: "candidate:3", mid: "0" });
  await settle();
  expect(pc.added.length).toBe(3);
});

test("local candidates go to the worker with their mid; the end of gathering does not", () => {
  const { rtc, peers, texts } = page();
  rtc.handle({ id: 1, op: "open", role: "offer", ice: [] });
  const pc = peers[0]!;
  expect(pc.config).toEqual({ iceServers: [] });
  pc.onicecandidate!({ candidate: { candidate: "candidate:a", sdpMid: "0" } });
  pc.onicecandidate!({ candidate: { candidate: "candidate:b", sdpMid: null } });
  pc.onicecandidate!({ candidate: null });
  expect(texts()).toEqual([
    { kind: "candidate", candidate: "candidate:a", mid: "0" },
    { kind: "candidate", candidate: "candidate:b" },
  ]);
});

test("datagrams: dropped before the channel opens, then both ways with the buffer handed over", () => {
  const { rtc, peers, posted, texts } = page();
  rtc.handle({ id: 2, op: "open", role: "offer", ice: [] });
  const ch = peers[0]!.channels[0]!;
  rtc.handle({ id: 2, op: "data", data: new Uint8Array([1, 9]).buffer });
  expect(ch.sent).toEqual([]);
  ch.open();
  expect(texts()).toContainEqual({ kind: "open" });
  const out = new Uint8Array([1, 2, 3]).buffer;
  rtc.handle({ id: 2, op: "data", data: out });
  expect(ch.sent).toEqual([out]);
  const back = new Uint8Array([0, 7]).buffer;
  ch.onmessage!({ data: back });
  ch.onmessage!({ data: "not a datagram" });
  const data = posted.filter((p) => p.msg.op === "data");
  expect(data).toEqual([{ msg: { id: 2, op: "data", data: back }, transfer: [back] }]);
});

test("a failed connection tells the worker closed, as a signal and as the close", () => {
  const { rtc, peers, posted } = page();
  rtc.handle({ id: 3, op: "open", role: "offer", ice: [] });
  const pc = peers[0]!;
  pc.state("connecting");
  pc.state("disconnected");
  expect(posted.filter((p) => p.msg.op === "closed")).toEqual([]);
  pc.state("failed");
  expect(posted.slice(-2).map((p) => p.msg)).toEqual([
    { id: 3, op: "text", text: '{"kind":"closed"}' },
    { id: 3, op: "closed" },
  ]);
  expect(pc.closed).toBe(true);
  expect(rtc.size).toBe(0);
  // A late channel close says nothing more.
  pc.channels[0]!.onclose?.({});
  expect(posted.filter((p) => p.msg.op === "closed").length).toBe(1);
});

test("the channel closing ends the link", () => {
  const { rtc, peers, posted } = page();
  rtc.handle({ id: 4, op: "open", role: "offer", ice: [] });
  peers[0]!.channels[0]!.onclose!({});
  expect(posted.map((p) => p.msg.op).slice(-2)).toEqual(["text", "closed"]);
});

test("answer role: answers the remote offer and takes the channel it opens", async () => {
  const { rtc, peers, posted, texts, send } = page();
  rtc.handle({ id: 6, op: "open", role: "answer", ice: ["stun:a", "stun:b"] });
  const pc = peers[0]!;
  expect(pc.channels).toEqual([]);
  send(6, { kind: "candidate", candidate: "candidate:x", mid: "0" });
  send(6, { kind: "offer", sdp: "v=0 remote offer" });
  await settle();
  await settle();
  expect(pc.remoteDescription).toEqual({ type: "offer", sdp: "v=0 remote offer" });
  expect(pc.localDescription).toEqual({ type: "answer", sdp: "v=0 answer" });
  expect(texts()).toEqual([{ kind: "answer", sdp: "v=0 answer" }]);
  expect(pc.added).toEqual([{ candidate: "candidate:x", sdpMid: "0" }]);
  const ch = new FakeChannel("h2");
  pc.ondatachannel!({ channel: ch });
  expect(ch.binaryType).toBe("arraybuffer");
  ch.open();
  expect(texts().at(-1)).toEqual({ kind: "open" });
  const b = new Uint8Array([4]).buffer;
  rtc.handle({ id: 6, op: "data", data: b });
  expect(ch.sent).toEqual([b]);
  ch.onmessage!({ data: b });
  expect(posted.at(-1)!.msg).toEqual({ id: 6, op: "data", data: b });
});

test("bye and close from the worker shut the connection without a word back", () => {
  const { rtc, peers, posted, send } = page();
  rtc.handle({ id: 7, op: "open", role: "answer", ice: [] });
  rtc.handle({ id: 8, op: "open", role: "answer", ice: [] });
  send(7, { kind: "bye" });
  rtc.handle({ id: 8, op: "close" });
  expect(peers.map((p) => p.closed)).toEqual([true, true]);
  expect(posted).toEqual([]);
  expect(rtc.size).toBe(0);
  rtc.handle({ id: 9, op: "open", role: "offer", ice: [] });
  rtc.closeAll();
  expect(peers[2]!.closed).toBe(true);
  expect(peers[2]!.channels[0]!.closed).toBe(true);
});

// The worker's proxy, through liveNet's imports.

function fakeRuntime() {
  const memory = new WebAssembly.Memory({ initial: 1 });
  let top = 1024;
  const events: { id: number; kind: number; payload: number[] }[] = [];
  const rt: NetRuntime = {
    memory,
    h2rt_alloc(len) {
      const p = top;
      top += len;
      return p;
    },
    h2rt_free() {},
    h2rt_net_event(id, kind, ptr, len) {
      events.push({ id, kind, payload: [...new Uint8Array(memory.buffer, ptr, len)] });
      return 0;
    },
  };
  const put = (b: Uint8Array) => {
    const p = rt.h2rt_alloc(b.length);
    new Uint8Array(memory.buffer, p, b.length).set(b);
    return p;
  };
  return { rt, events, put };
}

function worker() {
  const { rt, events, put } = fakeRuntime();
  const toPage: { msg: RtcToPage; transfer: Transferable[] }[] = [];
  const net = liveNet(() => rt, {
    xhr: () => ({}) as XhrLike,
    socket: () => ({}) as SocketLike,
    rtc: (msg, transfer) => toPage.push({ msg, transfer }),
  });
  const open = (id: number, json: string) => {
    const b = enc.encode(json);
    return net.net_rtc_open(id, put(b), b.length);
  };
  return { net, events, put, toPage, open };
}

test("the open's JSON: a role and the ICE servers", () => {
  expect(parseRtcOpen('{"role":"offer","ice":["stun:x",3]}')).toEqual({ role: "offer", ice: ["stun:x"] });
  expect(parseRtcOpen('{"role":"answer"}')).toEqual({ role: "answer", ice: [] });
  expect(parseRtcOpen('{"role":"host"}')).toBeNull();
  expect(parseRtcOpen("nope")).toBeNull();
});

test("net_rtc_open posts the open, and the socket is open at once", async () => {
  const { net, events, toPage, open, put } = worker();
  expect(open(11, '{"role":"offer","ice":["stun:stun.cloudflare.com:3478"]}')).toBe(0);
  expect(toPage).toEqual([{ msg: { id: 11, op: "open", role: "offer", ice: ["stun:stun.cloudflare.com:3478"] }, transfer: [] }]);
  // Open already: a send goes out before the open event is handed over.
  const t = enc.encode('{"kind":"bye"}');
  expect(net.net_ws_send(11, EVENT_TEXT, put(t), t.length)).toBe(0);
  expect(events).toEqual([]);
  await settle();
  expect(events.map((e) => [e.id, e.kind])).toEqual([[11, EVENT_OPEN]]);
  expect(toPage[1]!.msg).toEqual({ id: 11, op: "text", text: '{"kind":"bye"}' });
});

test("net_rtc_open refuses bad JSON, or no page to post to", () => {
  const { open } = worker();
  expect(open(1, "{")).toBe(1);
  expect(open(1, '{"role":"x"}')).toBe(1);
  const { rt, put } = fakeRuntime();
  const bare = liveNet(() => rt, { xhr: () => ({}) as XhrLike, socket: () => ({}) as SocketLike });
  const b = enc.encode('{"role":"offer","ice":[]}');
  expect(bare.net_rtc_open(1, put(b), b.length)).toBe(1);
});

test("a binary send posts its own buffer, transferred", () => {
  const { net, toPage, open, put } = worker();
  open(12, '{"role":"answer","ice":[]}');
  const p = put(new Uint8Array([2, 4, 6]));
  expect(net.net_ws_send(12, EVENT_BINARY, p, 3)).toBe(0);
  const sent = toPage.at(-1)!;
  expect(sent.msg.op).toBe("data");
  const data = (sent.msg as { data: ArrayBuffer }).data;
  expect([...new Uint8Array(data)]).toEqual([2, 4, 6]);
  expect(sent.transfer).toEqual([data]);
});

test("the page's texts, datagrams and close reach the runtime", async () => {
  const { net, events, open, put } = worker();
  open(13, '{"role":"offer","ice":[]}');
  await settle();
  net.rtcFromPage({ id: 13, op: "text", text: '{"kind":"open"}' });
  net.rtcFromPage({ id: 13, op: "data", data: new Uint8Array([3, 1]).buffer });
  net.rtcFromPage({ id: 99, op: "text", text: "for no one" });
  net.rtcFromPage({ id: 13, op: "closed" });
  expect(events.map((e) => [e.id, e.kind])).toEqual([
    [13, EVENT_OPEN],
    [13, EVENT_TEXT],
    [13, EVENT_BINARY],
    [13, EVENT_CLOSE],
  ]);
  expect(dec.decode(new Uint8Array(events[1]!.payload))).toBe('{"kind":"open"}');
  expect(events[2]!.payload).toEqual([3, 1]);
  expect(events[3]!.payload).toEqual([0, 0, ...enc.encode("the connection closed")]);
  const b = put(new Uint8Array([1]));
  expect(net.net_ws_send(13, EVENT_BINARY, b, 1)).toBe(1); // gone after its close
});

test("net_ws_close posts the close and silences the link", async () => {
  const { net, events, toPage, open } = worker();
  open(14, '{"role":"offer","ice":[]}');
  net.net_ws_close(14);
  expect(toPage.at(-1)!.msg).toEqual({ id: 14, op: "close" });
  net.rtcFromPage({ id: 14, op: "text", text: "late" });
  await settle();
  expect(events).toEqual([]); // not even the open: closed before it was handed over
  net.net_ws_close(14);
  expect(toPage.filter((p) => p.msg.op === "close").length).toBe(1);
});
