import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AGENT_PATH, agentsDir, loopbackOrigin, startAgentRelay, type RelayToPage } from "../mock/agentRelay";

test("the agents directory is where h2 agent looks", () => {
  expect(agentsDir({ HOME: "/Users/me" }, "darwin")).toBe("/Users/me/Library/Caches/h2recomp/agents");
  expect(agentsDir({ HOME: "/home/me" }, "linux")).toBe("/home/me/.cache/h2recomp/agents");
  expect(agentsDir({ HOME: "/home/me", XDG_CACHE_HOME: "/cache" }, "linux")).toBe("/cache/h2recomp/agents");
  expect(agentsDir({ HOME: "/home/me", XDG_CACHE_HOME: "relative" }, "linux")).toBe("/home/me/.cache/h2recomp/agents");
  expect(agentsDir({}, "darwin")).toBeNull();
  expect(agentsDir({ HOME: "C:\\Users\\me" }, "win32")).toBeNull();
});

test("only loopback pages may relay", () => {
  expect(loopbackOrigin(null)).toBe(true);
  expect(loopbackOrigin("http://localhost:5174")).toBe(true);
  expect(loopbackOrigin("http://127.0.0.1:5174")).toBe(true);
  expect(loopbackOrigin("https://live.forbes.red")).toBe(false);
  expect(loopbackOrigin("not a url")).toBe(false);
});

/** The page's side: every message the relay sent, and a wait for the next of a kind. */
function page(port: number) {
  const ws = new WebSocket(`ws://127.0.0.1:${port}${AGENT_PATH}`);
  const got: RelayToPage[] = [];
  const waiters: [(m: RelayToPage) => boolean, (m: RelayToPage) => void][] = [];
  ws.onmessage = (ev) => {
    const m = JSON.parse(String(ev.data)) as RelayToPage;
    got.push(m);
    for (const w of waiters.splice(0)) {
      if (w[0](m)) w[1](m);
      else waiters.push(w);
    }
  };
  const next = <T extends RelayToPage["t"]>(t: T) =>
    new Promise<Extract<RelayToPage, { t: T }>>((resolve) => {
      const seen = got.find((m) => m.t === t);
      if (seen) {
        got.splice(got.indexOf(seen), 1);
        return resolve(seen as Extract<RelayToPage, { t: T }>);
      }
      waiters.push([(m) => m.t === t, (m) => { got.splice(got.indexOf(m), 1); resolve(m as Extract<RelayToPage, { t: T }>); }]);
    });
  const opened = new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () => reject(new Error("the relay refused the page"));
  });
  return { ws, next, opened, send: (m: unknown) => ws.send(JSON.stringify(m)) };
}

function lineFrom(sock: Socket): Promise<string> {
  return new Promise((resolve) => {
    let held = "";
    const on = (chunk: Buffer) => {
      held += chunk.toString("utf8");
      const nl = held.indexOf("\n");
      if (nl >= 0) {
        sock.off("data", on);
        resolve(held.slice(0, nl));
      }
    };
    sock.on("data", on);
  });
}

test("a ready page gets a socket; its clients' lines go to the page and back", async () => {
  const dir = mkdtempSync(join(tmpdir(), "h2-agents-"));
  const relay = startAgentRelay({ port: 0, dir, log: () => {} });
  try {
    const p = page(relay.port);
    await p.opened;
    expect(relay.sockets()).toEqual([]);
    p.send({ t: "ready" });
    const { socket } = await p.next("listening");
    expect(socket.startsWith(join(dir, `browser-${process.pid}-`))).toBe(true);
    expect(socket.endsWith(".sock")).toBe(true);
    expect(relay.sockets()).toEqual([socket]);

    const client = connect(socket);
    await new Promise<void>((resolve) => client.on("connect", () => resolve()));
    const { id } = await p.next("open");
    client.write('{"jsonrpc":"2.0","id":1,"method":"session.status"}\n{"jsonrpc":"2.0","id":2,');
    const first = await p.next("line");
    expect(first).toEqual({ t: "line", id, line: '{"jsonrpc":"2.0","id":1,"method":"session.status"}' });
    client.write('"method":"session.methods"}\r\n');
    expect((await p.next("line")).line).toBe('{"jsonrpc":"2.0","id":2,"method":"session.methods"}');

    const answer = lineFrom(client);
    p.send({ t: "line", id, line: '{"jsonrpc":"2.0","id":1,"result":{}}' });
    expect(await answer).toBe('{"jsonrpc":"2.0","id":1,"result":{}}');

    // The runtime dropped the connection: the client's end closes.
    const ended = new Promise<void>((resolve) => client.on("close", () => resolve()));
    p.send({ t: "close", id });
    await ended;

    // A client that goes is closed on the page's side.
    const second = connect(socket);
    const { id: id2 } = await p.next("open");
    second.end();
    expect((await p.next("close")).id).toBe(id2);

    // The page goes: its socket with it.
    const gone = new Promise<void>((resolve) => { p.ws.onclose = () => resolve(); });
    p.ws.close();
    await gone;
    for (let i = 0; i < 50 && existsSync(socket); i++) await Bun.sleep(10);
    expect(existsSync(socket)).toBe(false);
    expect(relay.sockets()).toEqual([]);
  } finally {
    relay.stop();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a page from another site is refused", async () => {
  const dir = mkdtempSync(join(tmpdir(), "h2-agents-"));
  const relay = startAgentRelay({ port: 0, dir, log: () => {} });
  try {
    const res = await fetch(`http://127.0.0.1:${relay.port}${AGENT_PATH}`, {
      headers: { origin: "https://example.com", upgrade: "websocket", connection: "Upgrade", "sec-websocket-key": "dGhlIHNhbXBsZSBub25jZQ==", "sec-websocket-version": "13" },
    });
    expect(res.status).toBe(403);
    expect((await fetch(`http://127.0.0.1:${relay.port}/elsewhere`)).status).toBe(404);
  } finally {
    relay.stop();
    rmSync(dir, { recursive: true, force: true });
  }
});
