// h2r.forbes.red/editor/lite: the lite editor's entry (play/editor/lite/index.html,
// docs/editor/web-editor.md). Its own page, so Pages serves it as a static
// file with no client routing.

import { render } from "solid-js/web";
import "../../../web/src/styles/theme.css";
import "../styles.css";
import "./editor.css";
import { Editor } from "./Editor";

render(() => <Editor />, document.getElementById("root")!);
