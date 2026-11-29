// h2r in the browser (docs/runtime/web-play.md): one screen, ./Home.tsx.

import { render } from "solid-js/web";
import "../../web/src/styles/theme.css";
import "./styles.css";
import { Home } from "./Home";

render(() => <Home />, document.getElementById("root")!);
