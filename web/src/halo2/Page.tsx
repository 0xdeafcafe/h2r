// h2r in the browser (docs/apps/h2-web/web-play.md): the Live app's route at
// the room's addresses (ROOMS, src/routes.ts), a chunk of its own that loads only when the
// route opens (src/index.tsx), with three.js, the room and the workers behind
// it. One screen, ./Home.tsx, filling the window in its own box (`.h2p`,
// styles.css), with the page's own title, description and icon while it is
// open (its colour is ../themeColor.ts's, PLAY_THEME).

import { useLocation } from "@solidjs/router";
import { createEffect, createMemo, onCleanup, onMount } from "solid-js";
import { ROOMS, STUDIO_PAGE, roomOf } from "../routes";
import "./styles.css";
import { Home } from "./Home";
import { publicPath } from "./siteBlobs";

const TITLE = "h2r";
const DESCRIPTION = "h2r in the browser: open your own Halo 2 disc image or game folder. Nothing is uploaded; your files stay on your machine.";

/** Set `attr` of the first element `selector` names in <head> (made if missing) to `value`; the undo. */
function swap(selector: string, make: () => HTMLElement, attr: string, value: string): () => void {
  let el = document.head.querySelector<HTMLElement>(selector);
  const made = !el;
  if (!el) document.head.append((el = make()));
  const was = el.getAttribute(attr);
  el.setAttribute(attr, value);
  return () => {
    if (made) el.remove();
    else if (was !== null) el.setAttribute(attr, was);
  };
}

const meta = (name: string) => () => Object.assign(document.createElement("meta"), { name });

export default function Page() {
  const at = useLocation();
  const where = createMemo(() => roomOf(at.pathname) ?? { root: ROOMS[0], at: "room" as const });
  // Studio is a page of its own: its address under the other name (or any
  // that reached the app) loads it.
  createEffect(() => { if (where().at === "edit" && !location.pathname.startsWith(STUDIO_PAGE)) location.replace(STUDIO_PAGE); });
  onMount(() => {
    const title = document.title;
    document.title = TITLE;
    const undo = [
      swap('meta[name="description"]', meta("description"), "content", DESCRIPTION),
      swap('link[rel="icon"][type="image/svg+xml"]', () => Object.assign(document.createElement("link"), { rel: "icon", type: "image/svg+xml" }), "href", publicPath("favicon.svg")),
    ];
    onCleanup(() => {
      document.title = title;
      for (const f of undo) f();
    });
  });
  return (
    <div class="h2p">
      <Home where={where} />
    </div>
  );
}
