// h2r in the browser (docs/apps/h2-web/web-play.md): one screen, ./Home.tsx.

import { render } from "solid-js/web";
import "../../src/shared/theme.css";
import "./styles.css";
import { Home } from "./Home";

render(() => <Home />, document.getElementById("root")!);
