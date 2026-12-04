import { expect, test } from "bun:test";
import { accountsFromFile, liveOptions, signedIn } from "../../src/halo2/gameLive";
import { accountsFile, type LocalAccount } from "../../src/state/account";

const account = (server: string, xuid: string, gamertag: string): LocalAccount => ({
  xuid,
  gamertag,
  id: "id",
  server,
  server_id: "srv",
  kid: "kid",
  key: "private-d",
  x: "public-x",
});

const unhex = (s: string) => new Uint8Array(s.match(/../g)!.map((b) => parseInt(b, 16)));

test("the signed-in account is the one active on the page's own server", () => {
  const here = account("https://live.forbes.red", "0009000000000001", "Here");
  const other = account("https://live.forbes.red", "0009000000000002", "Other");
  const away = account("http://127.0.0.1:8075", "0009000000000001", "Away");
  const accounts = [away, other, here];
  expect(signedIn("https://live.forbes.red", accounts, { "https://live.forbes.red": "0009000000000001" })).toBe(here);
  expect(signedIn("https://live.forbes.red", accounts, { "http://127.0.0.1:8075": "0009000000000001" })).toBeNull();
  expect(signedIn("https://live.forbes.red", accounts, {})).toBeNull();
});

test("the options carry the origin, the seed and the accounts file in hex", () => {
  const me = account("https://live.forbes.red", "0009000000000001", "Here");
  const seed = new Uint8Array(32).fill(0xab);
  const text = liveOptions("https://live.forbes.red", me, seed);
  const pairs = Object.fromEntries(text.split("&").map((p) => p.split("=") as [string, string]));
  expect(pairs.live).toBe("https://live.forbes.red");
  expect(pairs.live_seed).toBe("ab".repeat(32));
  // The file `h2 live account import` reads: one entry, the key as a private JWK.
  const file = JSON.parse(new TextDecoder().decode(unhex(pairs.live_accounts!)));
  expect(file).toHaveLength(1);
  expect(file[0].xuid).toBe("0009000000000001");
  expect(file[0].key).toEqual({ kty: "OKP", crv: "Ed25519", x: "public-x", d: "private-d" });
  // No separator the runtime splits on survives into a value.
  expect(text).not.toMatch(/[ ;\t\n\r]/);
});

test("with no one signed in the game is on Live with no account", () => {
  const text = liveOptions("http://localhost:5181", null, new Uint8Array(32));
  expect(text).toBe(`live=http://localhost:5181&live_seed=${"00".repeat(32)}`);
  expect(() => liveOptions("http://localhost:5181", null, new Uint8Array(8))).toThrow();
});

test("an account made in game reads back as the site's record", () => {
  const me = account("https://live.forbes.red", "0009000000000042", "Visitor");
  // The page's own file round-trips.
  expect(accountsFromFile(accountsFile(me))).toEqual([me]);
  // The game's file (crates/live/live-hle account_setup `to_json`): the same
  // fields, the key a private JWK; an entry without a usable key is left out.
  const game = JSON.stringify([
    { xuid: "0009000000000043", gamertag: "Made", id: "acct:43", server: "https://live.forbes.red", server_id: "srv", kid: "k43", key: { kty: "OKP", crv: "Ed25519", x: "x43", d: "d43" } },
    { xuid: "0009000000000044", gamertag: "Waiting", server: "https://live.forbes.red", needs_code: true },
  ]);
  expect(accountsFromFile(game)).toEqual([
    { xuid: "0009000000000043", gamertag: "Made", id: "acct:43", server: "https://live.forbes.red", server_id: "srv", kid: "k43", key: "d43", x: "x43" },
  ]);
  expect(accountsFromFile("not json")).toEqual([]);
  expect(accountsFromFile("{}")).toEqual([]);
});
