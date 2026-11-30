import { expect, test } from "bun:test";
import {
  EVENT_BINARY,
  EVENT_CLOSE,
  EVENT_ERROR,
  EVENT_OPEN,
  EVENT_TEXT,
  closePayload,
  decodeRequest,
  encodeAnswer,
  liveNet,
  parseHeaders,
  sendRequest,
  type NetRuntime,
  type SocketLike,
  type XhrLike,
} from "../../src/halo2/liveNet";

const u32 = (v: number) => {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, v, true);
  return [...b];
};
const str = (s: string) => [...u32(new TextEncoder().encode(s).length), ...new TextEncoder().encode(s)];

/** The request net.rs's `a_request_goes_on_the_wire_field_by_field` writes. */
const REQUEST = new Uint8Array([...str("POST"), ...str("https://l/v1"), ...u32(1), ...str("Accept"), ...str("application/json"), ...u32(2500), ...str("hi")]);

/** A runtime with a memory, a bump allocator and the events it was handed. */
function fakeRuntime() {
  const memory = new WebAssembly.Memory({ initial: 1 });
  let top = 1024;
  const events: { id: number; kind: number; payload: number[] }[] = [];
  const freed: number[] = [];
  const rt: NetRuntime = {
    memory,
    h2rt_alloc(len) {
      const p = top;
      top += len;
      return p;
    },
    h2rt_free(ptr) {
      freed.push(ptr);
    },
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
  return { rt, events, freed, put, memory };
}

class FakeXhr implements XhrLike {
  static last: FakeXhr | null = null;
  responseType = "";
  timeout = 0;
  status = 0;
  statusText = "";
  responseURL = "";
  response: unknown = null;
  opened: [string, string, boolean] | null = null;
  headers: [string, string][] = [];
  sent: Uint8Array | null | undefined;
  constructor(private answer: (x: FakeXhr) => void) {
    FakeXhr.last = this;
  }
  open(method: string, url: string, async: boolean) {
    this.opened = [method, url, async];
  }
  setRequestHeader(name: string, value: string) {
    if (name.toLowerCase() === "content-length") throw new Error("refused");
    this.headers.push([name, value]);
  }
  send(body?: Uint8Array | null) {
    this.sent = body;
    this.answer(this);
  }
  getAllResponseHeaders() {
    return "content-type: application/json\r\nx-h2: 1\r\n";
  }
}

class FakeSocket implements SocketLike {
  binaryType = "blob";
  readyState = 0;
  sent: (string | Uint8Array)[] = [];
  closed: number | null = null;
  onopen: ((e: unknown) => void) | null = null;
  onmessage: ((e: { data: unknown }) => void) | null = null;
  onerror: ((e: unknown) => void) | null = null;
  onclose: ((e: { code: number; reason: string }) => void) | null = null;
  constructor(readonly url: string) {}
  send(data: string | Uint8Array) {
    this.sent.push(data);
  }
  close(code?: number) {
    this.closed = code ?? null;
  }
}

test("the runtime's request comes off the wire field by field", () => {
  expect(decodeRequest(REQUEST)).toEqual({
    method: "POST",
    url: "https://l/v1",
    headers: [["Accept", "application/json"]],
    timeoutMs: 2500,
    body: new TextEncoder().encode("hi"),
  });
  expect(() => decodeRequest(REQUEST.subarray(0, REQUEST.length - 1))).toThrow();
});

test("an answer goes on the wire as net.rs reads it", () => {
  const ok = encodeAnswer({ ok: true, status: 404, statusText: "Not Found", url: "u", headers: [["a", "b"]], body: new Uint8Array([7]) });
  expect([...ok]).toEqual([...u32(1), ...u32(404), ...str("Not Found"), ...str("u"), ...u32(1), ...str("a"), ...str("b"), ...u32(1), 7]);
  expect([...encodeAnswer({ ok: false, error: "down" })]).toEqual([...u32(0), ...str("down")]);
});

test("response headers parse in order", () => {
  expect(parseHeaders("content-type: text/plain\r\nx-a:  1 \r\n\r\nbad\n")).toEqual([
    ["content-type", "text/plain"],
    ["x-a", "1"],
  ]);
});

test("a request is synchronous, with its headers, timeout and body", () => {
  const a = sendRequest(decodeRequest(REQUEST), () =>
    new FakeXhr((x) => {
      x.status = 201;
      x.statusText = "Created";
      x.responseURL = "https://l/v1/final";
      x.response = new Uint8Array([1, 2]).buffer;
    }),
  );
  const x = FakeXhr.last!;
  expect(x.opened).toEqual(["POST", "https://l/v1", false]);
  expect(x.responseType).toBe("arraybuffer");
  expect(x.timeout).toBe(2500);
  expect(x.headers).toEqual([["Accept", "application/json"]]);
  expect([...x.sent!]).toEqual([104, 105]);
  expect(a).toEqual({
    ok: true,
    status: 201,
    statusText: "Created",
    url: "https://l/v1/final",
    headers: [
      ["content-type", "application/json"],
      ["x-h2", "1"],
    ],
    body: new Uint8Array([1, 2]),
  });
});

test("a request that throws or gets no answer is a transport error", () => {
  const q = { method: "GET", url: "https://l/", headers: [["Content-Length", "3"]] as [string, string][], timeoutMs: 0, body: new Uint8Array(0) };
  const thrown = sendRequest(q, () =>
    new FakeXhr(() => {
      throw new Error("NetworkError");
    }),
  );
  expect(thrown).toEqual({ ok: false, error: "GET https://l/: NetworkError" });
  expect(FakeXhr.last!.sent).toBeNull();
  expect(FakeXhr.last!.timeout).toBe(0);
  expect(sendRequest(q, () => new FakeXhr(() => {}))).toEqual({ ok: false, error: "GET https://l/: no answer" });
});

test("net_http answers in the runtime's memory", () => {
  const { rt, put, memory } = fakeRuntime();
  const net = liveNet(
    () => rt,
    {
      xhr: () =>
        new FakeXhr((x) => {
          x.status = 200;
          x.statusText = "OK";
          x.response = new Uint8Array([9]).buffer;
        }),
      socket: (url) => new FakeSocket(url),
    },
  );
  const len = net.net_http(put(REQUEST), REQUEST.length);
  const want = encodeAnswer({
    ok: true,
    status: 200,
    statusText: "OK",
    url: "https://l/v1",
    headers: [
      ["content-type", "application/json"],
      ["x-h2", "1"],
    ],
    body: new Uint8Array([9]),
  });
  expect(len).toBe(want.length);
  const p = rt.h2rt_alloc(len);
  net.net_http_take(p, len);
  expect([...new Uint8Array(memory.buffer, p, len)]).toEqual([...want]);
});

test("a socket's events reach the runtime as they come, and its sends wait for the open", () => {
  const { rt, events, freed, put } = fakeRuntime();
  const made: FakeSocket[] = [];
  const net = liveNet(() => rt, {
    xhr: () => new FakeXhr(() => {}),
    socket: (url) => {
      const s = new FakeSocket(url);
      made.push(s);
      return s;
    },
  });
  const url = new TextEncoder().encode("wss://l/v1/sessions/s/relay?ticket=a.b.c");
  expect(net.net_ws_open(7, put(url), url.length)).toBe(0);
  const ws = made[0]!;
  expect(ws.url).toBe("wss://l/v1/sessions/s/relay?ticket=a.b.c");
  expect(ws.binaryType).toBe("arraybuffer");
  const data = put(new Uint8Array([1, 2, 3]));
  expect(net.net_ws_send(7, EVENT_BINARY, data, 3)).toBe(1); // not open: the runtime keeps it
  ws.readyState = 1;
  ws.onopen!({});
  expect(net.net_ws_send(7, EVENT_BINARY, data, 3)).toBe(0);
  const text = new TextEncoder().encode("{}");
  expect(net.net_ws_send(7, EVENT_TEXT, put(text), text.length)).toBe(0);
  expect(ws.sent).toEqual([new Uint8Array([1, 2, 3]), "{}"]);
  ws.onmessage!({ data: new Uint8Array([4, 5]).buffer });
  ws.onmessage!({ data: '{"kind":"peer","present":true}' });
  ws.onerror!({});
  ws.onclose!({ code: 4403, reason: "no" });
  expect(events.map((e) => [e.id, e.kind])).toEqual([
    [7, EVENT_OPEN],
    [7, EVENT_BINARY],
    [7, EVENT_TEXT],
    [7, EVENT_ERROR],
    [7, EVENT_CLOSE],
  ]);
  expect(events[1]!.payload).toEqual([4, 5]);
  expect(new TextDecoder().decode(new Uint8Array(events[2]!.payload))).toBe('{"kind":"peer","present":true}');
  expect(events[4]!.payload).toEqual([...closePayload(4403, "no")]);
  expect(freed.length).toBe(3); // each payload's block, freed after
  expect(net.net_ws_send(7, EVENT_BINARY, data, 3)).toBe(1); // gone after its close
});

test("closing from the runtime's side silences the socket", () => {
  const { rt, events, put } = fakeRuntime();
  let ws: FakeSocket | null = null;
  const net = liveNet(() => rt, {
    xhr: () => new FakeXhr(() => {}),
    socket: (url) => (ws = new FakeSocket(url)),
  });
  const url = new TextEncoder().encode("wss://l/x");
  net.net_ws_open(1, put(url), url.length);
  net.net_ws_close(1);
  expect(ws!.closed).toBe(1000);
  expect(ws!.onmessage).toBeNull();
  net.net_ws_close(1); // twice is harmless
  expect(events).toEqual([]);
  const refused = liveNet(() => rt, {
    xhr: () => new FakeXhr(() => {}),
    socket: () => {
      throw new SyntaxError("bad url");
    },
  });
  expect(refused.net_ws_open(2, put(url), url.length)).toBe(1);
});

test("a close with no status is code 0", () => {
  expect([...closePayload(1005, "")]).toEqual([0, 0]);
  expect([...closePayload(1006, "x")]).toEqual([0xee, 0x03, 120]);
});
