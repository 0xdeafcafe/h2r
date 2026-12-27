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
	got, err := entryInvocation(r, 8)
	if err != nil || !strings.Contains(got, "render::lookup(input.ecx,input.esp,input_lane(&input,31),&mut *h)?;") || !strings.Contains(got, "output_lane(h.cpu,0,xmm0_0);") {
		t.Fatal(got, err)
	}
	for k, v := range map[int]string{4: "memory+machine", 6: "a:unknown:u32", 8: "eax:u16", 9: "00000001", 10: "ffffffff", 11: "1", 12: "1", 13: "4", 14: "unknown", 16: "no", 17: "unknown", 18: "2"} {
		changed := append([]string(nil), r...)
		changed[k] = v
		if _, err := entryInvocation(changed, 8); err == nil {
			t.Errorf("accepted column %d = %s", k, v)
		}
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
