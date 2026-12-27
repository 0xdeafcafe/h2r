package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestEntryABILocations(t *testing.T) {
	r := strings.Split(oxRow(entryABIHeader, map[int]string{
		0: "00012000", 1: "emitted", 3: "render::lookup", 4: "memory", 5: "stdcall",
		6: "renamed:ecx:u32,stack:esp:u32,other:xmm7_3:u32", 8: "eax:u32,xmm0_0:u32",
		9: "80000000", 10: "00000001", 11: "0", 12: "0", 13: "8", 14: "forward", 15: "no", 16: "yes", 17: "DivideError", 18: "3",
	}), "\t")
	got, err := entryInvocation(r, 8, 0)
	if err != nil || !strings.Contains(got, "render::lookup(input.ecx,input.esp,input_lane(&input,31),&mut *h)?;") || !strings.Contains(got, "output_lane(h.cpu,0,xmm0_0);") {
		t.Fatal(got, err)
	}
	for k, v := range map[int]string{4: "memory+machine", 6: "a:unknown:u32", 8: "eax:u16", 9: "00000001", 10: "ffffffff", 11: "1", 12: "1", 13: "4", 14: "unknown", 16: "no", 17: "unknown", 18: "2"} {
		changed := append([]string(nil), r...)
		changed[k] = v
		if _, err := entryInvocation(changed, 8, 0); err == nil {
			t.Errorf("accepted column %d = %s", k, v)
		}
	}
	if _, err := entryInvocation(r, 8, 2); err == nil {
		t.Fatal("accepted host lane on memory-only entry")
	}
	r[1], r[4] = "bridged", "word_host"
	if _, err := entryInvocation(r, 8, 2); err == nil {
		t.Fatal("accepted host lane on direct-only entry")
	}
	r[15] = "yes"
	if _, err := entryInvocation(r, 8, 1); err == nil {
		t.Fatal("accepted overlapping host and returned lanes")
	}
}
func TestEntryABIMustMatchExport(t *testing.T) {
	entries := map[string][]string{"00012000": {1: "emitted", 2: "lookup", 7: "ecx,edx"}}
	dir := discoveryWrite(t, map[string]string{"abi-calls.tsv": abiCallsHeader + "\n"})
	if _, err := readEntryABI(dir, entries); err == nil {
		t.Fatal("accepted orphan calls")
	}
	for _, results := range []string{"eax:u32,ecx:u32,edx:u32", "eax:u32,edx:u32,ecx:u32"} {
		row := oxRow(entryABIHeader, map[int]string{0: "00012000", 1: "emitted", 3: "lookup", 8: results})
		if err := os.WriteFile(filepath.Join(dir, "abi.tsv"), []byte(entryABIHeader+"\n"+row+"\n"), 0600); err != nil {
			t.Fatal(err)
		}
		if _, err := readEntryABI(dir, entries); (err == nil) != strings.HasSuffix(results, "edx:u32") {
			t.Fatal(results, err)
		}
	}
}

func TestStructuredCallbackReturnsExplicitLane(t *testing.T) {
	c := coverageFixture()
	c.discovery["edges.tsv"] += "00400000\tstored\t00001000\t00001000\n"
	c.export["results.tsv"] = resultsHeader + "\n" + registerProofRows("00001000", "8") + registerProofRows("00003000", "4")
	c.export["results-xmm.tsv"] = strings.Replace(unchangedXMM(), "xmm0_0\tunchanged", "xmm0_0\treturned", 1)
	c.replace(t, c.export, "entries.tsv", oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}), oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup", 7: "xmm0_0"}))
	c.export["abi.tsv"] = entryABIHeader + "\n" +
		oxRow(entryABIHeader, map[int]string{0: "00001000", 1: "bridged", 3: "game::lookup", 4: "word_host", 5: "stdcall", 6: "lane:xmm7_3:u32", 8: "eax:u32,xmm0_0:u32", 9: "80000000", 10: "00000001", 11: "0", 12: "0", 13: "4", 15: "yes", 16: "yes", 18: "1"}) + "\n" +
		oxRow(entryABIHeader, map[int]string{0: "00003000", 1: "emitted", 3: "plain", 4: "none", 5: "cdecl", 8: "eax:u32", 9: "00000000", 10: "00000000", 11: "0", 12: "0", 13: "0", 15: "no", 16: "no"}) + "\n"
	c.export["abi-calls.tsv"] = abiCallsHeader + "\n00001000\t00001002\t00004000\tcall\t10\t7\tplain\t8\t\t\t\t\t1\n"
	c.export["game.rs"] = "pub fn lookup<E>(lane:u32, host:&mut impl WordHost<Error=E>)->Result<(u32,u32),E> {\npub fn plain()->u32 {"
	discovery, export, tree, out := c.write(t)
	if err := generate(discovery, export, tree, out); err != nil {
		t.Fatal(err)
	}
	code := coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
	if !strings.Contains(code, "game::lookup(input_lane(&input,31),&mut *h)?; h.cpu.xmm = input.xmm;") || !strings.Contains(code, "output_lane(h.cpu,0,xmm0_0);") {
		t.Fatal("missing callback lane transfer")
	}
	c.replace(t, c.export, "results-xmm.tsv", "xmm7_3\tunchanged\t", "xmm7_3\thost\t")
	discovery, export, tree, out = c.write(t)
	if err := generate(discovery, export, tree, out); err != nil {
		t.Fatal(err)
	}
	code = coverageRead(t, filepath.Join(tree, "crates/apps/boot/src/oxidised_boundary.rs"))
	if !strings.Contains(code, "restore_input_lanes(h.cpu,&input,0x7ffffffe);") ||
		!strings.Contains(code, "output_lane(h.cpu,0,xmm0_0);") || strings.Contains(code, "h.cpu.xmm = input.xmm;") {
		t.Fatal("expected host lane 31 preserved, lane 0 returned and lanes 1..30 restored")
	}
	for _, status := range []string{"restored\t", "dropped_all_callers_known\t1"} {
		changed := *c
		changed.export = map[string]string{}
		for k, v := range c.export {
			changed.export[k] = v
		}
		changed.replace(t, changed.export, "results-xmm.tsv", "xmm0_1\tunchanged\t", "xmm0_1\t"+status)
		changed.retained(t, "incomplete callback XMM results")
	}
}
