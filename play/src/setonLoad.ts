// Loads what Seton Kim's dashboard screens need (./setonSkin.ts): the four
// plates, the type his lists are set in, and our cover for the picture orbs.
// They are public files under room/seton/, blobs on live.forbes.red like the
// room's others (./siteBlobs.ts). ./room.ts hands the result to the dashboard,
// which draws its own screens if these cannot be had.

import type { Skin } from "./dashboard";
import { MONO, SQUARE, makeSkin, type SetonArt } from "./setonSkin";
import { siteUrl } from "./siteBlobs";

/** Where the plates and the font are, under the base. */
export const SETON_FILES = "room/seton";
const PLATES = ["home", "games", "saved", "memory"] as const;

async function picture(path: string): Promise<HTMLImageElement> {
  const url = await siteUrl(path);
  return new Promise((done, failed) => {
    const image = new Image();
    image.onload = () => done(image);
    image.onerror = () => failed(new Error(`could not load ${path}`));
    image.src = url;
  });
}

async function typeface(): Promise<void> {
  const face = new FontFace("Share Tech Mono", `url(${await siteUrl(`${SETON_FILES}/ShareTechMono-Regular.ttf`)})`);
  document.fonts.add(await face.load());
}

export async function loadSeton(): Promise<Skin> {
  const [plates, cover] = await Promise.all([
    Promise.all(PLATES.map((name) => picture(`${SETON_FILES}/${name}.webp`))),
    picture("room/cover.webp").catch(() => null),
    typeface(),
    document.fonts.load(`16px ${SQUARE}`),
  ]);
  await document.fonts.load(`16px ${MONO}`);
  const art: SetonArt = { plates: { home: plates[0]!, games: plates[1]!, saved: plates[2]!, memory: plates[3]! }, cover };
  return makeSkin(art);
}
