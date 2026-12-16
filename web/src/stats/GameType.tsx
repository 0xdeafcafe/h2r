// A game type's page (docs/live/live-server/api/live-api-rules.md, "Game
// types"): its name, author, visibility and where its variants may play,
// the script (who scores, its Quick Options, opened read-only in the
// workbench), each preset with its settings in words and its `.h2variant`,
// and Delete for its author. The pure half is ../lib/gameTypes.ts.

import { For, Show, createResource, createSignal } from "solid-js";
import { A, useNavigate, useParams } from "@solidjs/router";
import { live } from "../state/live";
import { identity } from "../state/identity";
import { statsPath } from "../routes";
import { HOME_CRUMB } from "./modes";
import { Crumbs, Panel, Title, playerHref } from "./Layout";
import { shortHash } from "../admin/content";
import { longDate } from "./fmt";
import { checkRules } from "../lib/rules";
import { bundleHref, deleteGameType, fetchGameType, notFound, scriptHref, variantFileName, type GameType } from "../lib/gameTypes";
import "../styles/rules.css";

const CRUMB: [string, string] = ["Game Types", statsPath("/rules")];

/** Where a variant may play, in words. */
const PLAYS: Readonly<Record<string, string>> = { custom: "Custom games", hopper: "Matchmaking playlists", ranked: "Ranked playlists" };
export const eligibleWords = (eligible: readonly string[]): string =>
  eligible.length ? eligible.map((e) => PLAYS[e] ?? e).join(", ") : "Nowhere yet: the script policy lets it into no kind of game";

function GameTypeDetail(props: { gameType: GameType }) {
  const g = () => props.gameType;
  const navigate = useNavigate();
  const [busy, setBusy] = createSignal(false);
  const [msg, setMsg] = createSignal<string | null>(null);
  const mine = () => identity.me()?.xuid === g().author;
  // The script's own view: who scores, its carrier and its Quick Options
  // marks. A server that can't check it leaves the panel at its facts.
  const [script] = createResource(
    () => ({ source: g().source, api: live.server().api }),
    ({ source, api }) => checkRules(api, source).catch(() => null),
  );
  const view = () => (script.loading ? null : script() ?? null);

  async function remove() {
    const me = identity.me(), wk = live.wellKnown();
    const n = g().variants.length;
    if (!me || !wk || !confirm(`Delete the game type "${g().name}"${n ? ` and its ${n === 1 ? "preset" : `${n} presets`}` : ""}? Its links stop working.`)) return;
    setBusy(true);
    setMsg(null);
    try {
      await deleteGameType(live.server().api, wk.id, me, g().hash);
      navigate(`${statsPath("/rules")}?tab=types`);
    } catch (e) {
      setMsg(`couldn't delete it: ${(e as Error).message}`);
      setBusy(false);
    }
  }

  return (
    <div class="s-cols">
      <aside class="s-left">
        <Title>Game Type</Title>
        <Panel title="Script" sub="the rules its presets play by">
          <dl class="s-facts s-pad">
            <div><dt>Name</dt><dd>{g().name}</dd></div>
            <div><dt>Version</dt><dd>{g().version}</dd></div>
            <div><dt>Hash</dt><dd><code title={g().hash}>{shortHash(g().hash)}</code></dd></div>
            <Show when={view()?.carrier}>{(c) => <div><dt>Base game type</dt><dd>{c().label}</dd></div>}</Show>
            <Show when={view()?.scoring}>
              {(s) => <div><dt>Scored by</dt><dd>{s() === "carrier" ? view()?.carrier?.label ?? "The base game type" : "The script"}</dd></div>}
            </Show>
            <Show when={view()?.quick.length}>
              <div><dt>Quick Options</dt><dd>{view()!.quick.map((q) => q.label).join(", ")}</dd></div>
            </Show>
            <Show when={Object.keys(g().modules).length}>
              <div><dt>Modules</dt><dd>{Object.keys(g().modules).join(", ")}</dd></div>
            </Show>
            <div><dt>[ <A href={scriptHref(g().hash)}>open in the workbench</A> ]</dt><dd /></div>
          </dl>
        </Panel>
      </aside>
      <div class="s-right">
        <Title class="s-title--cap">{g().name}</Title>
        <div class="s-matte s-variant">
          <Show when={view()?.about}>{(a) => <p class="s-variant-desc">{a()}</p>}</Show>
          <dl class="s-facts">
            <div><dt>Author</dt><dd><A href={playerHref(g().gamertag || g().author)}>{g().gamertag || g().author}</A></dd></div>
            <div><dt>Published</dt><dd>{longDate(g().saved_at)}</dd></div>
            <div><dt>Visibility</dt><dd>{g().visibility === "unlisted" ? "Unlisted: only people with the link see it" : "Public: on the author's player page"}</dd></div>
            <div><dt>Plays in</dt><dd>{eligibleWords(g().eligible)}</dd></div>
          </dl>
          <div class="s-toolbar s-variant-bar">
            <A class="s-btn" href={scriptHref(g().hash)}>Open in the workbench</A>
            <Show when={mine()}>
              <button class="s-btn" onClick={() => void remove()} disabled={busy()}>Delete</button>
            </Show>
          </div>
          <Show when={msg()}>{(m) => <p class="s-pad s-rules-bad">{m()}</p>}</Show>
          <Show when={g().variants.length} fallback={<p class="s-pad s-rules-muted">No presets: the file holds no preset blocks. Its author adds them in the workbench.</p>}>
            <For each={g().variants}>
              {(p) => (
                <section class="s-preset" aria-label={`Preset ${p.name}`}>
                  <header class="s-preset-head">
                    <h3>{p.name}</h3>
                    <a class="s-btn" href={bundleHref(live.server().base, p.bundle_url)} download={variantFileName(p.name)}>Download .h2variant</a>
                  </header>
                  <Show when={p.description}><p class="s-variant-desc">{p.description}</p></Show>
                  <Show when={p.settings.length} fallback={<p class="s-pad s-rules-muted">The server sent no settings.</p>}>
                    <table class="s-grid">
                      <thead><tr><th>Setting</th><th>Value</th></tr></thead>
                      <tbody>
                        <For each={p.settings}>{(s) => <tr><td>{s.label}</td><td>{s.value}</td></tr>}</For>
                      </tbody>
                    </table>
                  </Show>
                </section>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}

export default function GameTypePage() {
  const params = useParams<{ hash: string }>();
  const [gameType] = createResource(
    () => ({ hash: params.hash ?? "", api: live.server().api }),
    ({ hash, api }) => fetchGameType(api, hash),
  );
  const loaded = () => (!gameType.error && !gameType.loading ? gameType() ?? null : null);
  return (
    <>
      <Crumbs trail={[HOME_CRUMB, CRUMB, [loaded()?.name ?? "Game Type"]]} />
      <Show when={!gameType.error} fallback={
        <div class="s-full">
          <Title class="s-title--bar">Game Type Not Found</Title>
          <p class="s-pad">{notFound(gameType.error) ? "No game type has that hash. It may have been deleted." : "Couldn't load this game type."} <A href={statsPath("/rules")}>Game Types</A></p>
        </div>
      }>
        <Show when={loaded()} keyed fallback={<p class="s-loading">Loading game type…</p>}>
          {(g) => <GameTypeDetail gameType={g} />}
        </Show>
      </Show>
    </>
  );
}
