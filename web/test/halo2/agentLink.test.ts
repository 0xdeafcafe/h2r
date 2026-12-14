import { expect, test } from "bun:test";
import { roomLaunch } from "../../src/halo2/liftedRun";
import { AGENT_PATH, agentUrl, bindAgent, bootOptions, connectAgent, decodeRecords, type AgentRuntime, type AgentSocket } from "../../src/halo2/agentLink";

test("only a page on this machine asks for the agent", () => {
  expect(agentUrl({ protocol: "http:", hostname: "localhost", host: "localhost:5174" })).toBe(`ws://localhost:5174${AGENT_PATH}`);
  expect(agentUrl({ protocol: "http:", hostname: "127.0.0.1", host: "127.0.0.1:5174" })).toBe(`ws://127.0.0.1:5174${AGENT_PATH}`);
  expect(agentUrl({ protocol: "https:", hostname: "[::1]", host: "[::1]:5174" })).toBe(`wss://[::1]:5174${AGENT_PATH}`);
  for (const hostname of ["live.forbes.red", "192.168.1.20", "localhost.example", "example.com"]) {
    expect(agentUrl({ protocol: "https:", hostname, host: hostname })).toBeNull();
  }
});

test("opening the disc keeps the requested level after the room URL changes", () => {
  const page = new URL("http://localhost:5174/couch?level=halo1%2Fbloodgulch&nocache&pace=off&agent=1");
  const launch = roomLaunch(page.search);
  page.href = new URL("/couch/halo2", page).href;
  expect(page.search).toBe("");
  expect(launch).toEqual({ level: "halo1/bloodgulch", liftCache: false });
  expect(bootOptions("", true, launch.level)).toBe("agent=1 level=halo1/bloodgulch");
  expect(bootOptions("", false, launch.level)).toBe("");
});

test("a qualified level only reaches a local agent boot", () => {
  expect(bootOptions("pace=off", false, "halo1/a10")).toBe("pace=off");
  expect(bootOptions("", true)).toBe("agent=1");
  expect(bootOptions("pace=off", true, "halo1/bloodgulch")).toBe("pace=off agent=1 level=halo1/bloodgulch");
  for (const bad of ["a10", "halo1/../a10", "halo1/a10 agent=0", "halo1/a10,pace=off"]) {
    expect(() => bootOptions("", true, bad)).toThrow("qualified level");
  }
});

test("the runtime's records decode one a line", () => {
  expect(decodeRecords('3 {"id":1}\n12\n3 {"id":2,"result":"a b"}\n')).toEqual([
    { id: 3, line: '{"id":1}' },
    { id: 12, line: null },
    { id: 3, line: '{"id":2,"result":"a b"}' },
  ]);
  expect(decodeRecords("")).toEqual([]);
});

class FakeSocket implements AgentSocket {
  readyState = 0;
  sent: unknown[] = [];
  closed = false;
  onopen: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close() {
    this.closed = true;
  }
  deliver(m: unknown) {
    this.onmessage?.({ data: JSON.stringify(m) });
  }
}

test("no relay, or not on localhost: the game boots without the agent", async () => {
  expect(await connectAgent(null)).toBeNull();
  const refused = new FakeSocket();
  const pending = connectAgent("ws://localhost:5174/__h2/agent", () => refused, 1000);
  refused.onerror?.({});
  expect(await pending).toBeNull();
  expect(refused.closed).toBe(true);
  const silent = new FakeSocket();
  expect(await connectAgent("ws://localhost:5174/__h2/agent", () => silent, 5)).toBeNull();
  expect(silent.closed).toBe(true);
  expect(await connectAgent("ws://localhost:5174/__h2/agent", () => { throw new Error("no WebSocket"); })).toBeNull();
});

test("the relay's connections reach the runtime and its answers go back", async () => {
  const socket = new FakeSocket();
  const pending = connectAgent("ws://localhost:5174/__h2/agent", () => socket, 1000);
  socket.onopen?.({});
  const link = await pending;
  expect(link).not.toBeNull();
  const calls: string[] = [];
  let waiting = "";
  const rt: AgentRuntime = {
    open: (id) => calls.push(`open ${id}`),
    line: (id, line) => {
      calls.push(`line ${id} ${line}`);
      waiting += `${id} {"jsonrpc":"2.0","id":1,"result":{}}\n`;
    },
    close: (id) => {
      calls.push(`close ${id}`);
      waiting += `${id}\n`;
    },
    serve: () => {
      const text = waiting;
      waiting = "";
      return text;
    },
  };
  const logs: string[] = [];
  const agent = bindAgent(link!, rt, (t) => logs.push(t));
  expect(socket.sent).toEqual([{ t: "ready" }]);
  socket.deliver({ t: "listening", socket: "/tmp/agents/browser-1-1.sock" });
  expect(logs.join("\n")).toContain("/tmp/agents/browser-1-1.sock");
  socket.deliver({ t: "open", id: 4 });
  socket.deliver({ t: "line", id: 4, line: '{"jsonrpc":"2.0","id":1,"method":"session.status"}' });
  socket.deliver({ t: "close", id: 4 });
  expect(calls).toEqual(["open 4", 'line 4 {"jsonrpc":"2.0","id":1,"method":"session.status"}', "close 4"]);
  expect(socket.sent.slice(1)).toEqual([
    { t: "line", id: 4, line: '{"jsonrpc":"2.0","id":1,"result":{}}' },
    { t: "close", id: 4 },
  ]);
  // A step's serve carries what came due meanwhile.
  waiting = "7 {}\n";
  agent.serve();
  expect(socket.sent.at(-1)).toEqual({ t: "line", id: 7, line: "{}" });
});

test("a runtime that throws ends the link", async () => {
  const socket = new FakeSocket();
  const pending = connectAgent("ws://localhost:5174/__h2/agent", () => socket, 1000);
  socket.onopen?.({});
  const link = (await pending)!;
  const logs: string[] = [];
  bindAgent(
    link,
    { open: () => { throw new Error("h2rt_agent_open answered 1"); }, line() {}, close() {}, serve: () => "" },
    (t) => logs.push(t),
  );
  socket.deliver({ t: "open", id: 1 });
  expect(socket.closed).toBe(true);
  expect(logs.at(-1)).toContain("h2rt_agent_open answered 1");
});
