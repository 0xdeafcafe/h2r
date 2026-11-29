// h2r in the browser (docs/runtime/web-play.md): the open screen, the
// landing menu over Amsterdam once a disc is open, and the disc report,
// one at a time.

import { Match, Switch, createSignal } from "solid-js";
import { render } from "solid-js/web";
import "../../web/src/styles/theme.css";
import "./styles.css";
import { GameMenu } from "./GameMenu";
import { Landing } from "./Landing";
import { Report } from "./Report";
import type { Opened } from "./disc";

type Screen = { at: "game" } | { at: "land"; opened: Opened } | { at: "report"; opened: Opened };

function App() {
  const [screen, setScreen] = createSignal<Screen>({ at: "game" });
  return (
    <Switch>
      <Match when={screen().at === "game"}>
        <GameMenu onOpened={(opened) => setScreen({ at: "land", opened })} />
      </Match>
      <Match when={(() => { const s = screen(); return s.at === "land" ? s : null; })()}>
        {(s) => (
          <Landing
            opened={s().opened}
            onTags={() => setScreen({ at: "report", opened: s().opened })}
            onOther={() => setScreen({ at: "game" })}
          />
        )}
      </Match>
      <Match when={(() => { const s = screen(); return s.at === "report" ? s : null; })()}>
        {(s) => <Report opened={s().opened} onBack={() => setScreen({ at: "land", opened: s().opened })} />}
      </Match>
    </Switch>
  );
}

render(() => <App />, document.getElementById("root")!);
