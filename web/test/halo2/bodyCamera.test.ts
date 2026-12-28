import { expect, test } from "bun:test";
import { camerasOf, refusal } from "../../src/halo2/studio/bodyCamera";
import { droppedVideo } from "../../src/halo2/studio/model";
import { isHere, onlyHere } from "../../src/halo2/studio/onlyHere";

const SITE = "https://ick.example/couch/worker.js";

test("only this site's own files are here", () => {
  expect(isHere("/halo2/body/pose_landmarker_full.task", SITE)).toBe(true);
  expect(isHere("data:application/octet-stream,", SITE)).toBe(true);
  for (const url of ["https://odml.pa.googleapis.com/v1/log", "http://ick.example/a", "//evil.example/x", "https://ick.example:8443/a", "https://"]) expect(isHere(url, SITE)).toBe(false);
});

test("nothing leaves a scope that is kept here, and its files are read", async () => {
  const asked: string[] = [];
  const scope = { fetch: async (url: string) => { asked.push(url); return new Response("x"); }, navigator: { sendBeacon: () => true } } as unknown as Parameters<typeof onlyHere>[0] & { XMLHttpRequest: new () => unknown; WebSocket: new (url: string) => unknown };
  onlyHere(scope, SITE);
  await scope.fetch("/halo2/body/a.wasm");
  await expect(scope.fetch("https://odml.pa.googleapis.com/v1/log", { method: "POST" })).rejects.toThrow("leaves this site");
  await expect(scope.fetch("/v1/anything", { method: "POST" })).rejects.toThrow("leaves this site");
  expect(asked).toEqual(["/halo2/body/a.wasm"]);
  expect(() => new scope.XMLHttpRequest()).toThrow("leaves this site");
  expect(() => new scope.WebSocket("wss://a.example")).toThrow("leaves this site");
  expect((scope.navigator as Navigator).sendBeacon("/x")).toBe(false);
  expect(() => { (scope as { fetch: unknown }).fetch = () => null; }).toThrow();
});

test("a camera has no name before it is allowed", () => {
  expect(camerasOf([{ kind: "videoinput", deviceId: "", label: "" }, { kind: "audioinput", deviceId: "m", label: "Mic" }])).toEqual([{ id: "", name: "Your camera" }]);
  expect(camerasOf([{ kind: "videoinput", deviceId: "a", label: "Desk" }])).toEqual([{ id: "a", name: "Desk" }]);
  expect(camerasOf([])).toEqual([]);
});

test("a refusal says what to do", () => {
  expect(refusal("NotAllowedError", "")).toContain("Allow it for this site");
  expect(refusal("AbortError", "gone")).toContain("gone");
});

test("one video that is dropped is motion capture's", () => {
  expect(droppedVideo([{ name: "Wave.MOV" }])?.name).toBe("Wave.MOV");
  expect(droppedVideo([{ name: "a.mp4" }, { name: "b.mp4" }])).toBeUndefined();
  expect(droppedVideo([{ name: "a.wav" }])).toBeUndefined();
});
