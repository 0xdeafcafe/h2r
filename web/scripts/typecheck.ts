// `bun run typecheck`: both projects (the Live app, tsconfig.json; the halo2
// page, halo2/tsconfig.json), each run to the end so one's errors don't hide
// the other's. Fails if either does.
import { $ } from "bun";

let failed = false;
for (const project of ["tsconfig.json", "halo2/tsconfig.json"]) {
  console.log(`tsc -p ${project}`);
  const done = await $`tsc --noEmit -p ${project}`.nothrow();
  if (done.exitCode !== 0) failed = true;
}
process.exit(failed ? 1 : 0);
