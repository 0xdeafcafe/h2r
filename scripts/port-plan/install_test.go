package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestEntryABI(t *testing.T) {
	src := "pub fn lookup<E>(ecx: u32, stack: u32, host: &mut impl WordHost<Error = E>,) -> Result<(u32, u32), E> {"
	got, err := invocation("table::lookup", "edi", src)
	if err != nil || got != "let input = *h.cpu; (h.cpu.eax,h.cpu.edi) = oxidised::table::lookup(input.ecx,input.esp,&mut *h)?;" {
		t.Fatal(got, err)
	}
	for _, bad := range []string{"xmm0", "esp", "eax", "edi,edi", ""} {
		if _, err := invocation("lookup", bad, src); err == nil {
			t.Errorf("accepted result %q", bad)
		}
	}
	if _, err := invocation("lookup", "edi", strings.Replace(src, "ecx", "xmm0", 1)); err == nil {
		t.Error("accepted XMM argument")
	}
	if _, err := invocation("bad();::lookup", "edi", src); err == nil {
		t.Error("accepted invalid symbol")
	}
}

func TestHostTargetsIncludeLinkedCalls(t *testing.T) {
	dir := t.TempDir()
	write := func(name, text string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(text), 0600); err != nil {
			t.Fatal(err)
		}
	}
	write("native-hosts.tsv", "entry\n00012340\n")
	write("bridges.tsv", "caller\ttarget\tcleanup_bytes\treason\n00012010\t00012340\t4\tcycle\n00012020\tindirect\t0\tunknown\n")
	entries := map[string][]string{
		"00012000": {1: "bridged", 6: "00012010"},
		"00012010": {1: "bridged", 6: ""},
		"00012020": {1: "bridged", 6: ""},
		"00012030": {1: "bridged", 6: "00012010,00012020"},
	}
	got, err := hostTargets(dir, dir, entries)
	if err != nil || got["00012000"] != "(0x00012340,4)," || got["00012030"] != "" {
		t.Fatal(got, err)
	}
}
