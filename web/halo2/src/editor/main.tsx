// /halo2/editor/lite/: the lite editor's entry (web/halo2/editor/lite/index.html,
// docs/editor/web-editor.md). Its own page, so Pages serves it as a static
// file with no client routing.

import { render } from "solid-js/web";
import "../../../src/shared/theme.css";
import "../styles.css";
import "./editor.css";
import { Editor } from "./Editor";

render(() => <Editor />, document.getElementById("root")!);
