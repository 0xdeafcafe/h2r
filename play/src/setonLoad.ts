// Loads what Seton Kim's dashboard screens need (./setonSkin.ts): the four
// plates, the type his lists are set in, and our cover for the picture orbs.
// ./room.ts imports this file only when the build has the screens and the
// address asks for them, so a build without them ships none of it.

import home from "./assets/seton/home.webp?url";
import games from "./assets/seton/games.webp?url";
import saved from "./assets/seton/saved.webp?url";
import memory from "./assets/seton/memory.webp?url";
import mono from "./assets/seton/ShareTechMono-Regular.ttf?url";
import type { Skin } from "./dashboard";
import { MONO, SQUARE, makeSkin, type SetonArt } from "./setonSkin";

function picture(url: string): Promise<HTMLImageElement> {
  return new Promise((done, failed) => {
    const image = new Image();
    image.onload = () => done(image);
    image.onerror = () => failed(new Error(`could not load ${url}`));
    image.src = url;
  });
}

export async function loadSeton(): Promise<Skin> {
  const face = new FontFace("Share Tech Mono", `url(${mono})`);
  const [plates, cover] = await Promise.all([
    Promise.all([home, games, saved, memory].map(picture)),
    picture("/room/cover.webp").catch(() => null),
    face.load().then((loaded) => { document.fonts.add(loaded); }),
    document.fonts.load(`16px ${SQUARE}`),
  ]);
  await document.fonts.load(`16px ${MONO}`);
  const art: SetonArt = { plates: { home: plates[0]!, games: plates[1]!, saved: plates[2]!, memory: plates[3]! }, cover };
  return makeSkin(art);
}
