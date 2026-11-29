// h2r in the browser (docs/runtime/web-play.md): the dashboard, the open
// screen, the landing menu over Amsterdam once a disc is open, and the disc
// report, one at a time.

import { Match, Switch, createSignal } from "solid-js";
import { render } from "solid-js/web";
import "../../web/src/styles/theme.css";
import "./styles.css";
import { Dashboard } from "./Dashboard";
import { GameMenu } from "./GameMenu";
import { Landing } from "./Landing";
import { Report } from "./Report";
import type { Opened } from "./disc";

type Screen = { at: "dash" } | { at: "game" } | { at: "land"; opened: Opened } | { at: "report"; opened: Opened };

function App() {
  const [screen, setScreen] = createSignal<Screen>({ at: "dash" });
  return (
    <Switch>
      <Match when={screen().at === "dash"}>
        <Dashboard onGame={() => setScreen({ at: "game" })} />
      </Match>
      <Match when={screen().at === "game"}>
        <GameMenu onBack={() => setScreen({ at: "dash" })} onOpened={(opened) => setScreen({ at: "land", opened })} />
      </Match>
      <Match when={(() => { const s = screen(); return s.at === "land" ? s : null; })()}>
        {(s) => (
          <Landing
            opened={s().opened}
            onTags={() => setScreen({ at: "report", opened: s().opened })}
            onOther={() => setScreen({ at: "game" })}
            onDash={() => setScreen({ at: "dash" })}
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
