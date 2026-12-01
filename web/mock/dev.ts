// `bun run dev`: the mock server and Vite together; Vite proxies /v1,
// /healthz and /.well-known to the mock. `bun run dev --live` runs Vite
// alone against the real server (H2_LIVE_URL, default https://live.forbes.red),
// its game art too (docs/live/web/web-app.md).

const live = process.argv.includes("--live");
const env = live
  ? { ...process.env, H2_LIVE_URL: process.env.H2_LIVE_URL ?? "https://live.forbes.red", H2_GAME_ART_URL: process.env.H2_GAME_ART_URL ?? process.env.H2_LIVE_URL ?? "https://live.forbes.red" }
  : process.env;

const procs = [
  ...(live ? [] : [Bun.spawn(["bun", "run", "mock/server.ts"], { stdout: "inherit", stderr: "inherit", env })]),
  Bun.spawn(["bunx", "--bun", "vite"], { stdout: "inherit", stderr: "inherit", env }),
];

const stop = () => { for (const p of procs) p.kill(); process.exit(0); };
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
await Promise.race(procs.map((p) => p.exited));
stop();
export {};
