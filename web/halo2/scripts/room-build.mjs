// Every step of rebuilding the Xbox room, in order (docs/runtime/web-room.md,
// "Rebuilding the room"): the console's stand-in, the bake, the pack into
// public/room/, the dashboard's pictures from the page, and the fallback
// stills into docs/images/web-room/. Run from web/:
//
//   bun run room                       the room as the scripts draw it
//   bun run room:cover PICTURE         the same, with your own picture on the game case
//   bun run room:poster PICTURE        the same, with your own picture in the poster frame
//
//   bun scripts/room-build.mjs [--cover PICTURE] [--dir DIR] [--blender PATH]
//       [--xbox FILE.glb] [--samples 96] [--no-stills]
//
// --cover takes any picture Blender reads (PNG, JPEG, WebP). It is scaled and
// cropped about its middle to the case's front, 540 by 760, baked onto the
// case and written as public/room/cover.webp for the dashboard's orb. Without
// it the cover is the one room_cover.py draws. Nothing is downloaded either
// way: the picture is one you supply and have the right to publish.
//
// Needs Blender 4.5 (--blender, $BLENDER, or the application's usual place)
// and, for the stills, puppeteer-core and a local Chrome (room-shots.mjs).
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const play = join(here, "..");
const flag = (name) => process.argv.includes(`--${name}`);
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};

const cover = arg("cover");
if (flag("cover") && (!cover || !existsSync(cover))) throw new Error(`--cover: no picture at ${cover ?? "(nothing given)"}`);
const poster = arg("poster");
if (flag("poster") && (!poster || !existsSync(poster))) throw new Error(`--poster: no picture at ${poster ?? "(nothing given)"}`);
const dir = resolve(arg("dir", join(tmpdir(), "h2r-room")));
const samples = arg("samples", "96");
const blender = arg("blender", process.env.BLENDER)
  ?? ["/Applications/Blender.app/Contents/MacOS/Blender"].find((path) => existsSync(path))
  ?? "blender";
mkdirSync(dir, { recursive: true });

/** Run one step, its output passed through; false if it failed. */
function run(what, command, args, { needed = true } = {}) {
  console.log(`\n== ${what}`);
  const done = spawnSync(command, args, { cwd: play, stdio: "inherit" });
  const ok = !done.error && done.status === 0;
  if (!ok && needed) throw new Error(`${what} failed${done.error ? `: ${done.error.message}` : ""}`);
  return ok;
}
const script = (name, ...args) => [blender, ["-b", "--python", join(here, name), "--", ...args]];

let xbox = arg("xbox");
if (!xbox) {
  run("the console's stand-in", ...script("xbox_placeholder.py", "--out", dir));
  xbox = join(dir, "xbox.glb");
}
const room = ["--out", dir, "--xbox", resolve(xbox), ...(cover ? ["--cover", resolve(cover)] : []), ...(poster ? ["--poster", resolve(poster)] : [])];
run("the bake", ...script("room.py", ...room, "--bake", "--samples", samples));
// The console in public/room/ stays as it is; xbox_import.py or `room-pack.mjs --xbox` replaces it.
run("the pack", process.execPath, [join(here, "room-pack.mjs"), "--room", dir]);

if (!flag("no-stills")) {
  const shot = run("the dashboard's pictures", process.execPath, [join(here, "room-shots.mjs"), "--out", dir, "--only", "picture-nodisc,picture-disc"], { needed: false });
  if (!shot) {
    console.warn("\nThe stills in docs/images/web-room/ are unchanged: room-shots.mjs could not run (see its message above).");
  } else {
    run("the stills", ...script("room.py", ...room, "--stills", "--samples", samples,
      "--screen-nodisc", join(dir, "picture-nodisc.png"), "--screen-disc", join(dir, "picture-disc.png")));
    const stills = join(play, "..", "..", "docs", "images", "web-room");
    for (const state of ["nodisc", "disc"]) {
      for (const shape of ["wide", "tall"]) copyFileSync(join(dir, `still-${state}-${shape}.webp`), join(stills, `still-${state}-${shape}.webp`));
    }
  }
}
console.log(`\nThe room is in ${join(play, "public", "room")}; the intermediates are in ${dir}.`);
