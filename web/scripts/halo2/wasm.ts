// `bun run wasm`: build crates/apps/h2-web for the browser and copy it to
// public/halo2/h2-web.wasm, where the page loads it (/halo2/h2-web.wasm).
// Needs the wasm32 target: `rustup target add wasm32-unknown-unknown`.
//
// The boot load (feature `boot`, on by default) brings in the game's asset
// crates. Until they are seen building for wasm32 in the Pages check, a
// failed build falls back to the module without it: the reports still
// deploy, and the page says the boot load isn't in this build
// (docs/apps/h2-web/web-play.md, "The boot load"). The intro movie (feature
// `movie`) is in both builds.
import { $ } from "bun";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { H2W, missing } from "../../src/halo2/moduleImports";

const root = resolve(import.meta.dir, "../../..");
const build = $`cargo build -p h2-web --release --target wasm32-unknown-unknown`.cwd(root).nothrow();
if ((await build).exitCode !== 0) {
  console.warn("h2-web with the boot load did not build for wasm32; building it without (feature `boot` off)");
  await $`cargo build -p h2-web --release --target wasm32-unknown-unknown --no-default-features --features module,movie`.cwd(root);
}
const target = process.env.CARGO_TARGET_DIR ?? resolve(root, "target");
const built = resolve(target, "wasm32-unknown-unknown/release/h2_web.wasm");
// The worker starts the module without wasm-bindgen's glue: a module that asks
// for more than the worker gives would build, and open no disc.
const asks = missing(await WebAssembly.compile(readFileSync(built)), { h2w: H2W });
if (asks.length) throw new Error(`h2-web.wasm asks the page for what worker.ts doesn't give: ${asks.join(", ")}`);
mkdirSync(resolve(import.meta.dir, "../../public/halo2"), { recursive: true });
copyFileSync(
  built,
  resolve(import.meta.dir, "../../public/halo2/h2-web.wasm"),
);
console.log("public/halo2/h2-web.wasm");
