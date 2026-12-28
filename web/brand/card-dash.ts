// The dashboard's card: its own scene (src/xdash/) with the orb and none of
// the menu, since nothing on a picture can be pressed. The link's own title
// says the name.

import { createXdash } from "../src/xdash/scene";

const [W, H] = [1200, 630];
/** The scene's clock, in seconds: the menu settled, the orb mid-turn. */
const SECONDS = 6;
/** The orb's height, as a share of the card's. */
const SIZE = 0.82;
/** The menu's items, their arms and the select pod, by their scene names. */
const MENU = /^(theMenuItems|Main_select_)/;

const canvas = document.getElementById("c") as HTMLCanvasElement;
const x = createXdash(canvas);
x.resize(W, H);
x.scene.traverse((o) => { if (MENU.test(o.name)) o.visible = false; });

x.update(SECONDS);
const box = x.orb();
// The orb in the middle of the card.
const k = SIZE / (box.y1 - box.y0);
const [mx, my] = [(box.x0 + box.x1) / 2, (box.y0 + box.y1) / 2];
// The view is the window's own, scaled and moved: the same picture, closer.
x.camera.setViewOffset(W, H, (mx - 0.5 / k) * W, (my - 0.5 / k) * H, W / k, H / k);

const frame = () => { x.render(SECONDS); requestAnimationFrame(frame); };
frame();
requestAnimationFrame(() => requestAnimationFrame(() => { (window as unknown as { cardReady: boolean }).cardReady = true; }));
