// A stand-in disc for looking at the room's phases in development without
// a real one (Home.tsx, `?room=`; docs/apps/h2-web/web-room.md, "Looking at a
// phase"). It has a retail disc's shape and nothing on it.

import type { Opened } from "./disc";
import { HALO2_TITLE_ID, type MapReport } from "./report";
import type { Remembered } from "./remember";

const MAPS = ["mainmenu", "shared", "single_player_shared", "ascension", "beavercreek", "burial_mounds", "coagulation", "colossus", "cyclotron", "foundation", "headlong", "lockout", "midship"];

export function demoDisc(): Opened {
  const maps: MapReport[] = MAPS.map((name) => ({ path: `maps/${name}.map`, bytes: 0, name, kind: name === "mainmenu" ? "main menu" : name.includes("shared") ? "shared" : "multiplayer", scenario: "", tags: 0, groups: [] }));
  return {
    report: {
      source: "iso",
      partition_offset: 0,
      files: maps.length + 1,
      xbe: { path: "default.xbe", bytes: 0, title_id: HALO2_TITLE_ID, title_name: "Halo 2", version: 1, kind: "retail", base: 0, entry: 0, size_of_image: 0, sections: [], libraries: [] },
      maps,
      problems: [],
    },
    tags: async () => [],
    where: () => ({ handle: 0 }),
    menuAudioSource: async () => new Blob(),
    file: () => undefined,
    intro: null,
    executable: null,
    font: () => ({ handle: 0 }),
  };
}

/** A stand-in remembered disc whose browser never grants it again, for the
 * permission's AskQuestion (`?room=ask`): YES asks again, NO leaves it. */
export function demoRemembered(): Remembered {
  const handle = {
    kind: "file",
    name: "halo2.iso",
    queryPermission: async () => "prompt",
    requestPermission: async () => "denied",
  } as unknown as Remembered["handle"];
  return { kind: "iso", name: "halo2.iso", handle };
}

/** A stand-in remembered disc whose last boot broke (`?room=broke`): the
 * room's line says so, and the list offers to try it anyway. */
export function demoBroken(): Remembered {
  return { ...demoRemembered(), size: 7_838_695_424, modified: 0, boot: { state: "broke", at: 0, message: "Step 0 trapped: unreachable" } };
}
