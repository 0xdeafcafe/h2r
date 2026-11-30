import { expect, test } from "bun:test";
import { PadPorts, type PortPad } from "../../src/halo2/padPorts";
import { portNames, portReports } from "../../src/halo2/pageInput";

/** A pad at `index` named `id`, with nothing held. */
const pad = (index: number, id = `pad ${index}`): PortPad => ({ index, id, buttons: [], axes: [] });

/** The pad names on each port after a read of the browser's list. */
const names = (ports: PadPorts, pads: (PortPad | null)[]) => ports.assign(pads).map((p) => p?.id ?? null);

test("pads take ports 1 to 4 in the order they connect", () => {
  const ports = new PadPorts();
  expect(names(ports, [pad(0)])).toEqual(["pad 0", null, null, null]);
  expect(names(ports, [pad(0), pad(1)])).toEqual(["pad 0", "pad 1", null, null]);
});

test("pad 1 unplugging leaves pad 2 on port 2 and port 1 empty", () => {
  const ports = new PadPorts();
  names(ports, [pad(0), pad(1)]);
  expect(names(ports, [null, pad(1)])).toEqual([null, "pad 1", null, null]);
  // A disconnected entry the browser keeps in its list is unplugged too.
  expect(names(ports, [{ ...pad(0), connected: false }, pad(1)])).toEqual([null, "pad 1", null, null]);
});

test("a new pad fills the lowest free port", () => {
  const ports = new PadPorts();
  names(ports, [pad(0), pad(1), pad(2)]);
  names(ports, [null, pad(1), pad(2)]);
  expect(names(ports, [null, pad(1), pad(2), pad(3)])).toEqual(["pad 3", "pad 1", "pad 2", null]);
  // A different pad on a freed index is a new pad, not the old one back.
  const swapped = new PadPorts();
  names(swapped, [pad(0, "a"), pad(1, "b")]);
  names(swapped, [null, pad(1, "b")]);
  expect(names(swapped, [pad(0, "c"), pad(1, "b")])).toEqual(["c", "b", null, null]);
});

test("four pads fill the four ports, and a fifth waits for a free one", () => {
  const ports = new PadPorts();
  const five = [pad(0), pad(1), pad(2), pad(3), pad(4)];
  expect(names(ports, five)).toEqual(["pad 0", "pad 1", "pad 2", "pad 3"]);
  expect(ports.ports()).toEqual(["0:pad 0", "1:pad 1", "2:pad 2", "3:pad 3"]);
  // Pad 3 unplugs: the fifth takes its port, the others stay.
  expect(names(ports, [pad(0), pad(1), null, pad(3), pad(4)])).toEqual(["pad 0", "pad 1", "pad 4", "pad 3"]);
});

test("the game's reports and names follow the map's ports", () => {
  const ports = new PadPorts();
  const held = { ...pad(1), buttons: [{ value: 1, pressed: true }] };
  portReports([pad(0), pad(1)], true, ports);
  const reports = portReports([null, held], true, ports);
  expect(reports[0]).toBeNull();
  expect(reports[1]?.[1]).toBe(0xff);
  expect(portNames([null, held], ports)).toEqual([null, "pad 1", null, null]);
});
