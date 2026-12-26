// Map packages on the current server, and the maps Forge map variants
// build, looked up by map_id as pages need them (lib/maps.ts has the
// rules). An id is asked for once per page load, and the answer kept
// until the server changes; reads are reactive and return `loading` until
// the answer is in.

import { createSignal } from "solid-js";
import { live } from "./live";
import { gameArt, mapGame, mapTitle } from "./gameart";
import { mapFilesFor } from "../map/views";
import { PackageCache, geometryChoice, lookupName, mapGroupLabel, packageImageUrl, packageTitle, type MapSummary, type PackageLookup } from "../lib/maps";
import { variantLookup } from "../lib/mapVariants";
import { bundleHref } from "../lib/gameTypes";

const [version, setVersion] = createSignal(0);
let cache: PackageCache | null = null;
let cacheFor = "";

function current(): PackageCache {
  const api = live.server().api;
  if (!cache || cacheFor !== api) {
    cacheFor = api;
    const mine = new PackageCache(
      (id) => live.api().mapPackage(id), () => { if (cache === mine) setVersion((v) => v + 1); },
      undefined, undefined, async (id) => { const r = await live.api().mapVariantOf(id); return variantLookup(r.status, r.body); },
    );
    cache = mine;
  }
  return cache;
}

/** What the server says about a map_id; null for none. Reactive. */
export function packageLookup(mapId: string | null | undefined): PackageLookup | null {
  if (!mapId) return null;
  version();
  return current().get(mapId);
}

/** Remembers packages a list returned (the catalog, the admin list). */
export function seedPackages(maps: readonly MapSummary[]) {
  current().seed(maps);
}

type GameMap = { map: string; map_id?: string | null };

/** The map's name for a game: its package's or map variant's name, else
 *  the base map's title. Reactive. */
export function gameMapTitle(g: GameMap): string {
  return packageTitle(packageLookup(g.map_id), mapTitle(g.map));
}

/** The label of a group of games keyed by `mapGroupKey`: the package's
 *  or map variant's name, else "<Base title> (modded)". Reactive. */
export function gameMapGroupLabel(g: GameMap): string {
  // A Halo 1 or Halo 3 map is served as a package of the import's, not a
  // mod of a Halo 2 map: its own name, unless the package was published.
  const lookup = packageLookup(g.map_id);
  if (mapGame(g.map) && lookupName(lookup) === null) return mapTitle(g.map);
  return mapGroupLabel(g.map_id, lookup, mapTitle(g.map));
}

/** The package's own image URL, or the map variant's preview picture, when
 *  it has one. Reactive. */
export function packageImage(mapId: string | null | undefined): string | null {
  const lookup = packageLookup(mapId);
  if (lookup?.state === "variant") return lookup.variant.preview_url && bundleHref(live.server().base, lookup.variant.preview_url);
  return packageImageUrl(live.server().api, lookup);
}

/** True when the game's package changed the level's geometry, so the base
 *  map's glb would be wrong: the 3D view says so instead. The art manifest
 *  carries no geometry hash for the base, so any `geometry` counts. Reactive. */
export function geometryChanged(g: GameMap): boolean {
  // Another game's map is drawn from its own level.
  if (mapGame(g.map)) return false;
  // So is a mod's the art extracted from the patched map.
  if (hasModGeometry(g.map_id)) return false;
  return geometryChoice(packageLookup(g.map_id)) === "changed";
}

/** True when the server's art has an installed mod's own geometry for the
 *  MapId (`h2 live assets extract` resolves the mods under the data root).
 *  Reactive. */
export function hasModGeometry(mapId: string | null | undefined): boolean {
  if (!mapId) return false;
  const hit = mapFilesFor(gameArt()?.manifest.maps, null, mapId);
  return !!hit?.files.geometry;
}
