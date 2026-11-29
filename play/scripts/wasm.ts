// `bun run wasm`: build crates/apps/h2-web for the browser and copy it to
// public/h2-web.wasm, where the page loads it. Needs the wasm32 target:
// `rustup target add wasm32-unknown-unknown`.
import { $ } from "bun";
import { copyFileSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dir, "../..");
await $`cargo build -p h2-web --release --target wasm32-unknown-unknown`.cwd(root);
const target = process.env.CARGO_TARGET_DIR ?? resolve(root, "target");
mkdirSync(resolve(import.meta.dir, "../public"), { recursive: true });
copyFileSync(
  resolve(target, "wasm32-unknown-unknown/release/h2_web.wasm"),
  resolve(import.meta.dir, "../public/h2-web.wasm"),
);
console.log("public/h2-web.wasm");
