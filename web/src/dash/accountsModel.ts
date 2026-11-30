// The SIGN IN List's model (docs/live/web/xdash/accounts.md): the accounts
// this browser keeps for the server, the active one first, then the ways in,
// as xdash/accounts.ts lays them on retail's account selection. Kept pure so
// the tests run it without the page; Dashboard.tsx hands it identity's
// accounts and each account's emblem.

import { accountRows, type AccountsModel } from "../xdash/accounts";

/** The List's title on SIGN IN (Q5: retail's SELECT ACCOUNT). */
export const SIGN_IN_TITLE = "SIGN IN";

/** An account's emblem: the server's picture, and the art pack's to fall back on. */
export interface EmblemUrls { picture: string | null; fallback: string | null }

/** The SIGN IN List for these kept accounts, `active` the signed-in one. */
export function signInModel(
  kept: readonly { xuid: string; gamertag: string }[],
  active: string | null,
  emblemOf: (xuid: string) => EmblemUrls = () => ({ picture: null, fallback: null }),
): AccountsModel {
  return { title: SIGN_IN_TITLE, rows: accountRows(kept.map((a) => ({ xuid: a.xuid, gamertag: a.gamertag, ...emblemOf(a.xuid) })), active) };
}

/** Where each row goes on A (design.md, "1. LIST"): a kept account signs in
 * here and flies home; SIGN IN WITH A CODE opens the field list in the
 * List's place (accountFlow.ts); NEW ACCOUNT the create path's gamertag
 * keyboard (accountFlow.ts); IMPORT ACCOUNT the import page, whatever
 * pressed it (Q7). */
export type RowAction =
  | { kind: "signIn"; xuid: string }
  | { kind: "fields" }
  | { kind: "create" }
  | { kind: "go"; href: string };

export function rowAction(row: { key: string; kind: string }): RowAction {
  switch (row.kind) {
    case "code": return { kind: "fields" };
    case "new": return { kind: "create" };
    case "import": return { kind: "go", href: "/dash/server/import" };
    default: return { kind: "signIn", xuid: row.key };
  }
}
