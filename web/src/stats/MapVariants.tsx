// Forge map variants (docs/live/live-server/api/live-api-rules.md, "Map
// variants"): a map's page with its variants, every map's variants on one
// page, and a variant's page with what it changes, Download (into the
// signed-in account's list, which the game fetches at sign-in) and Delete
// for its author. The signed-in account's unlisted ones, which its lobbies
// put there, are beside the list. The pure half is ../lib/mapVariants.ts.

import { For, Show, createResource, createSignal, type JSX } from "solid-js";
import { A, useNavigate, useParams } from "@solidjs/router";
import { live } from "../state/live";
import { identity } from "../state/identity";
import { mapTitle } from "../state/gameart";
import { HOME_CRUMB } from "./modes";
import { issueToken } from "../admin/token";
import { Crumbs, Panel, Title, playerHref } from "./Layout";
import { dotDate, longDate } from "./fmt";
import ModPicture from "../components/ModPicture";
import { bundleHref, notFound } from "../lib/gameTypes";
import {
  changeRows, changesText, deleteMapVariant, fetchMapVariant, fetchMapVariantList, fetchMapVariants, keepMapVariant, mapHref, mapVariantHref,
  mapVariantsHref, type MapVariant,
} from "../lib/mapVariants";
import "../styles/mods.css";
import "../styles/rules.css";

const CRUMB: [string, string] = ["Map Variants", mapVariantsHref()];

const authorName = (v: MapVariant): string => v.author.gamertag || v.author.xuid;

function Picture(props: { variant: MapVariant }) {
  const sources = () => (props.variant.preview_url ? [bundleHref(live.server().base, props.variant.preview_url)] : []);
  return <ModPicture sources={sources()} base={props.variant.base_map} name={props.variant.name} />;
}

function Side(props: { children?: JSX.Element }) {
  return (
    <aside class="s-left">
      <Title>Map Variants</Title>
      {props.children}
      <Panel title="Playing One" sub="downloads happen in the game">
        <p class="s-pad s-mod-note">Download puts a variant in your list on Live. The game fetches your list when you sign in, and the lobby's Map screen offers each one under its map.</p>
      </Panel>
    </aside>
  );
}

export function VariantRow(props: { variant: MapVariant; showMap: boolean }) {
  const v = () => props.variant;
  return (
    <li class="s-mod">
      <A href={mapVariantHref(v().id)} class="s-mod-pic" tabindex="-1" aria-hidden="true"><Picture variant={v()} /></A>
      <div class="s-mod-body">
        <div class="s-mod-head"><A href={mapVariantHref(v().id)} class="s-mod-name">{v().name}</A></div>
        <p class="s-mod-by">Made by <A href={playerHref(authorName(v()))}>{authorName(v())}</A></p>
        <Show when={v().description}><p class="s-mod-desc">{v().description}</p></Show>
        <ul class="s-mod-meta">
          <Show when={props.showMap}><li><A href={mapHref(v().base_map)}>{mapTitle(v().base_map)}</A></li></Show>
          <li>{changesText(v().counts)}</li>
          <li>{dotDate(v().created)}</li>
        </ul>
      </div>
    </li>
  );
}

/** The signed-in account's list, read with its token, so its unlisted
 *  variants are in it. */
function createMine() {
  return createResource(
    () => { const me = identity.me(), wk = live.wellKnown(); return me ? { api: live.server().api, me, aud: wk?.id ?? null } : null; },
    async ({ api, me, aud }) => fetchMapVariantList(api, me.xuid, aud ? await issueToken(me, aud, "read") : null),
  );
}

/** The account's own unlisted variants, each a link to the page that
 *  deletes it; nothing when it has none. */
export function UnlistedPanel(props: { items: readonly MapVariant[] }) {
  const items = () => props.items.filter((v) => v.unlisted);
  return (
    <Show when={items().length}>
      <Panel title="Your Unlisted Variants" sub="only you see these here">
        <p class="s-pad s-mod-note">The game puts a variant here when your lobby plays on it, so the others can fetch it. Open one to delete it.</p>
        <ul class="s-mini-list">
          <For each={items()}>{(v) => <li><A href={mapVariantHref(v.id)}>{v.name}</A><span class="s-dim">{mapTitle(v.base_map)} · {dotDate(v.created)}</span></li>}</For>
        </ul>
      </Panel>
    </Show>
  );
}

/** The listed variants of `map`, or of every map. */
export function VariantList(props: { map: string | null; items: readonly MapVariant[] }) {
  return (
    <ul class="s-mods">
      <For each={props.items} fallback={<li class="s-empty">{props.map ? `Nobody has shared a variant of ${mapTitle(props.map)} yet.` : "Nobody has shared a map variant on this server yet."} Upload one from the game: Forge, the variant's menu, Upload to Xbox Live.</li>}>
        {(v) => <VariantRow variant={v} showMap={!props.map} />}
      </For>
    </ul>
  );
}

export default function MapVariants() {
  const params = useParams<{ map: string }>();
  const map = () => params.map?.toLowerCase() || null;
  const [list] = createResource(
    () => ({ api: live.server().api, map: map() }),
    ({ api, map }) => fetchMapVariants(api, map),
  );
  const [mine] = createMine();
  const title = () => { const m = map(); return m ? mapTitle(m) : "Map Variants"; };
  return (
    <>
      <Crumbs trail={map() ? [HOME_CRUMB, CRUMB, [title()]] : [HOME_CRUMB, [CRUMB[0]]]} />
      <div class="s-cols">
        <Side><UnlistedPanel items={mine.error ? [] : mine() ?? []} /></Side>
        <div class="s-right">
          <Title class="s-title--cap" back={map() ? ["All maps", mapVariantsHref()] : undefined}>{title()}</Title>
          <div class="s-matte s-mods-wrap">
            <Show when={!list.error} fallback={<p class="s-empty s-bad">Couldn't load the map variants: {(list.error as Error).message}</p>}>
              <Show when={!list.loading && list()} fallback={<p class="s-loading">Loading map variants…</p>}>
                {(items) => <VariantList map={map()} items={items()} />}
              </Show>
            </Show>
          </div>
        </div>
      </div>
    </>
  );
}

/** Where a variant stands with the reader's list. */
export type Kept = "signed-out" | "unlisted" | "mine-unlisted" | "mine" | "in" | "out";

const KEPT_NOTE: Readonly<Record<Kept, string>> = {
  "signed-out": "Sign in to put it in your list.",
  unlisted: "Unlisted: kept for the lobby it was played in, so it can't be downloaded.",
  "mine-unlisted": "It's yours, and unlisted: only players in a lobby on it can fetch it. A lobby that plays on it again puts it back.",
  mine: "It's yours, so it is in your list.",
  in: "In your list: the game fetches it when you next sign in.",
  out: "Puts it in your list, for the game to fetch when you next sign in.",
};

export function VariantDetail(props: { variant: MapVariant; kept: Kept; busy: boolean; message?: string | null; onKeep: (keep: boolean) => void; onDelete: () => void }) {
  const v = () => props.variant;
  return (
    <div class="s-cols">
      <Side>
        <Panel title="Base Map"><p class="s-pad"><A href={mapHref(v().base_map)}>More variants of {mapTitle(v().base_map)}</A></p></Panel>
      </Side>
      <div class="s-right">
        <Title class="s-title--cap">{v().name}</Title>
        <div class="s-matte s-variant">
          <div class="s-mod-hero"><Picture variant={v()} /></div>
          <Show when={v().description}><p class="s-variant-desc s-pad">{v().description}</p></Show>
          <dl class="s-facts">
            <div><dt>Map</dt><dd><A href={mapHref(v().base_map)}>{mapTitle(v().base_map)}</A></dd></div>
            <div><dt>Author</dt><dd><A href={playerHref(authorName(v()))}>{authorName(v())}</A></dd></div>
            <div><dt>Shared</dt><dd>{longDate(v().created)}</dd></div>
          </dl>
          <div class="s-toolbar s-variant-bar">
            <Show when={props.kept === "in"} fallback={
              <button class="s-btn" onClick={() => props.onKeep(true)} disabled={props.busy || props.kept !== "out"}>Download</button>
            }>
              <button class="s-btn" onClick={() => props.onKeep(false)} disabled={props.busy}>Remove from my list</button>
            </Show>
            <Show when={props.kept === "mine" || props.kept === "mine-unlisted"}>
              <button class="s-btn" onClick={() => props.onDelete()} disabled={props.busy}>Delete</button>
            </Show>
            <span class="s-rules-muted" role="status">{KEPT_NOTE[props.kept]}</span>
          </div>
          <Show when={props.message}>{(m) => <p class="s-pad s-rules-bad">{m()}</p>}</Show>
          <Show when={changeRows(v().counts).length} fallback={<p class="s-pad s-rules-muted">It changes nothing on the map.</p>}>
            <table class="s-grid">
              <thead><tr><th>Changes</th><th>Count</th></tr></thead>
              <tbody><For each={changeRows(v().counts)}>{(r) => <tr><td>{r.label}</td><td>{r.count}</td></tr>}</For></tbody>
            </table>
          </Show>
        </div>
      </div>
    </div>
  );
}

export function MapVariantPage() {
  const params = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal<string | null>(null);
  const [variant] = createResource(
    () => ({ id: params.id ?? "", api: live.server().api }),
    ({ id, api }) => fetchMapVariant(api, id),
  );
  const [mine, { refetch }] = createMine();
  const loaded = () => (!variant.error && !variant.loading ? variant() ?? null : null);
  const kept = (v: MapVariant): Kept => {
    const me = identity.me();
    if (!me) return "signed-out";
    if (v.author.xuid === me.xuid) return v.unlisted ? "mine-unlisted" : "mine";
    if (v.unlisted) return "unlisted";
    return !mine.error && mine()?.some((x) => x.id === v.id) ? "in" : "out";
  };

  async function run(what: string, call: (api: string, aud: string, me: NonNullable<ReturnType<typeof identity.me>>) => Promise<void>): Promise<boolean> {
    const me = identity.me(), wk = live.wellKnown();
    if (!me || !wk) return false;
    setBusy(true);
    setMessage(null);
    try {
      await call(live.server().api, wk.id, me);
      return true;
    } catch (e) {
      setMessage(`couldn't ${what}: ${(e as Error).message}`);
      return false;
    } finally {
      setBusy(false);
    }
  }
  async function keep(v: MapVariant, on: boolean) {
    if (await run(on ? "download it" : "take it out of your list", (api, aud, me) => keepMapVariant(api, aud, me, v.id, on))) await refetch();
  }
  async function remove(v: MapVariant) {
    if (!confirm(`Delete the map variant "${v.name}"? It leaves everyone's list, and a playlist or lobby on it can't load it.`)) return;
    if (await run("delete it", (api, aud, me) => deleteMapVariant(api, aud, me, v.id))) navigate(mapHref(v.base_map));
  }

  return (
    <>
      <Crumbs trail={[HOME_CRUMB, CRUMB, [loaded()?.name ?? "Map Variant"]]} />
      <Show when={!variant.error} fallback={
        <div class="s-full">
          <Title class="s-title--bar">Map Variant Not Found</Title>
          <p class="s-pad">{notFound(variant.error) ? "No map variant has that id. It may have been deleted." : "Couldn't load this map variant."} <A href={mapVariantsHref()}>Map Variants</A></p>
        </div>
      }>
        <Show when={loaded()} keyed fallback={<p class="s-loading">Loading map variant…</p>}>
          {(v) => <VariantDetail variant={v} kept={kept(v)} busy={busy()} message={message()} onKeep={(on) => void keep(v, on)} onDelete={() => void remove(v)} />}
        </Show>
      </Show>
    </>
  );
}
