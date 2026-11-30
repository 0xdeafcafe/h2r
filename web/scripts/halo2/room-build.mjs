// Every step of rebuilding the Xbox room, in order (docs/apps/h2-web/web-room.md,
// "Rebuilding the room"): the console's stand-in, the bake, the pack into
// public/halo2/room/, the dashboard's pictures from the page, and the fallback
// stills into docs/images/web-room/. Run from web/:
//
//   bun run room                       the room as the scripts draw it
//   bun run room:cover PICTURE         the same, with your own picture on the game case
//   bun run room:poster PICTURE        the same, with your own picture in the poster frame
//
//   bun scripts/halo2/room-build.mjs [--cover PICTURE] [--dir DIR] [--blender PATH]
//       [--xbox FILE.glb] [--samples 96] [--no-stills]
//
// --cover takes any picture Blender reads (PNG, JPEG, WebP). It is scaled and
// cropped about its middle to the case's front, 540 by 760, baked onto the
// case and written as public/halo2/room/cover.webp for the dashboard's orb.
// --poster is the same for the framed poster, kept as public/halo2/room/poster.webp.
// Without them the build bakes the committed public/halo2/room/cover.webp and
// public/halo2/room/poster.webp, and leaves both files byte for byte as they were,
// so a rebuild never drops the owner's pictures; only with neither file there
// do room_cover.py's cover and room.py's poster stand in. Nothing is
// downloaded either way: the pictures are ones you supply and have the right
// to publish.
//
// Needs Blender 4.5 (--blender, $BLENDER, or the application's usual place)
// and, for the stills, puppeteer-core and a local Chrome (room-shots.mjs).
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, "..", "..");
const flag = (name) => process.argv.includes(`--${name}`);
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};

const dir = resolve(arg("dir", join(tmpdir(), "h2r-room")));
const shipped = join(web, "public", "halo2", "room");
mkdirSync(dir, { recursive: true });

/** A picture flag's file: the one given, else the committed one (copied out
 * first, since the pack writes over it), else none. */
function picture(name) {
  const given = arg(name);
  if (flag(name)) {
    if (!given || !existsSync(given)) throw new Error(`--${name}: no picture at ${given ?? "(nothing given)"}`);
    return { path: given };
  }
  const committed = join(shipped, `${name}.webp`);
  if (!existsSync(committed)) return {};
  const bytes = readFileSync(committed);
  const path = join(dir, `${name}-committed.webp`);
  writeFileSync(path, bytes);
  console.log(`--${name}: the committed ${committed}`);
  return { path, bytes, committed };
}
const { path: cover, ...coverKept } = picture("cover");
const { path: poster, ...posterKept } = picture("poster");
const samples = arg("samples", "96");
const blender = arg("blender", process.env.BLENDER)
  ?? ["/Applications/Blender.app/Contents/MacOS/Blender"].find((path) => existsSync(path))
  ?? "blender";

/** Run one step, its output passed through; false if it failed. */
function run(what, command, args, { needed = true } = {}) {
  console.log(`\n== ${what}`);
  const done = spawnSync(command, args, { cwd: web, stdio: "inherit" });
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
// The console in public/halo2/room/ stays as it is; xbox_import.py or `room-pack.mjs --xbox` replaces it.
run("the pack", process.execPath, [join(here, "room-pack.mjs"), "--room", dir]);
// The pack writes the bake's re-encoded cover; a committed picture goes back as it was.
for (const kept of [coverKept, posterKept]) if (kept.bytes) writeFileSync(kept.committed, kept.bytes);

if (!flag("no-stills")) {
  const shot = run("the dashboard's pictures", process.execPath, [join(here, "room-shots.mjs"), "--out", dir, "--only", "picture-nodisc,picture-disc"], { needed: false });
  if (!shot) {
    console.warn("\nThe stills in docs/images/web-room/ are unchanged: room-shots.mjs could not run (see its message above).");
  } else {
    run("the stills", ...script("room.py", ...room, "--stills", "--samples", samples,
      "--screen-nodisc", join(dir, "picture-nodisc.png"), "--screen-disc", join(dir, "picture-disc.png")));
    const stills = join(web, "..", "docs", "images", "web-room");
    for (const state of ["nodisc", "disc"]) {
      for (const shape of ["wide", "tall"]) copyFileSync(join(dir, `still-${state}-${shape}.webp`), join(stills, `still-${state}-${shape}.webp`));
    }
  }
}
console.log(`\nThe room is in ${shipped}; the intermediates are in ${dir}.`);
