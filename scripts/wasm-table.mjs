// How many slots the function table a wasm module imports must have, printed.
// With a second argument, fail when that is more than so many.
// node scripts/wasm-table.mjs MODULE.wasm [MOST]
import { readFileSync } from "node:fs";

const [file, most] = process.argv.slice(2);
const bytes = readFileSync(file);
let at = 8;
const byte = () => bytes[at++];
const number = () => {
  for (let out = 0, by = 1; ; by *= 128) {
    const b = byte();
    out += (b & 127) * by;
    if (b < 128) return out;
  }
};
const skip = () => { const long = number(); at += long; };
const limits = () => {
  const flags = byte();
  const least = number();
  if (flags & 1) number();
  return least;
};

/** The least size of each function table among the imports. */
function tables() {
  const count = number();
  const found = [];
  for (let i = 0; i < count; i++) {
    skip();
    skip();
    const kind = byte();
    if (kind === 0) number();
    else if (kind === 1) {
      const functions = byte() === 0x70;
      const least = limits();
      if (functions) found.push(least);
    } else if (kind === 2) limits();
    else if (kind === 3) at += 2;
    else throw new Error(`${file}: an import of a kind this does not read (${kind})`);
  }
  return found;
}

const IMPORTS = 2;
let found = [];
while (at < bytes.length) {
  const section = byte();
  const size = number();
  if (section === IMPORTS) {
    found = tables();
    break;
  }
  at += size;
}
if (found.length !== 1) throw new Error(`${file}: imports ${found.length} function tables, wanted 1`);
console.log(found[0]);
if (most && found[0] > Number(most)) {
  console.error(`${file} needs a table of ${found[0]} functions and gets ${most}: raise table_slots in scripts/studio-web.sh`);
  process.exit(1);
}
