package main

import (
	"strings"
	"testing"
)

const (
	abiPlainFixture  = "00012000\tunknown\t00012200\tcall\t10\t7\tplain\t4\t\t\t\t\t1\n"
	abiWideFixture   = "00012000\t00012004\t00012200\tcall\t47\t39\twide\t4\tffffffff\t00000020\t00010000\tyes\t2\n"
	abiBridgeFixture = "00012000\t00012200\t4\tcallee\n"
)

func TestABICallShapes(t *testing.T) {
	check := func(row string, wide bool) bool {
		return supportedABICall(strings.Split(strings.TrimSuffix(row, "\n"), "\t"), wide)
	}
	if !check(abiPlainFixture, false) || !check(abiWideFixture, true) || check(abiWideFixture, false) {
		t.Fatal("expected plain calls always and full XMM frames only with both ledgers")
	}
	for _, bad := range []string{
		strings.Replace(abiWideFixture, "ffffffff", "fffffffe", 1),
		strings.Replace(abiWideFixture, "00000020", "00000021", 1),
		strings.Replace(abiWideFixture, "00010000", "00010001", 1),
		strings.Replace(abiWideFixture, "yes", "unknown", 1),
		strings.Replace(abiWideFixture, "call", "tail", 1),
		strings.Replace(abiWideFixture, "39", "42", 1),
		strings.Replace(abiPlainFixture, "10", "14", 1),
		strings.Replace(abiPlainFixture, "plain", "import", 1),
	} {
		if check(bad, true) {
			t.Errorf("accepted unsupported shape %q", bad)
		}
	}
}

func TestABICallCoverage(t *testing.T) {
	entries := map[string][]string{
		"00012000": {"00012000", "bridged", "", "", "", "", "00012100"},
		"00012100": {"00012100", "bridged", "", "", "", "", "00012000"},
	}
	screen := func(calls, bridges string, wide bool) (map[string]bool, error) {
		dir := discoveryWrite(t, map[string]string{
			"abi-calls.tsv": abiCallsHeader + "\n" + calls,
			"bridges.tsv":   "caller\ttarget\tcleanup_bytes\treason\n" + bridges,
		})
		return screenABICalls(dir, entries, wide)
	}
	both := abiPlainFixture + abiWideFixture
	if blocked, err := screen(both, abiBridgeFixture, false); err != nil || !blocked["00012000"] || !blocked["00012100"] {
		t.Fatalf("missed unsupported call or linked caller: %v, %v", blocked, err)
	}
	if blocked, err := screen(both, abiBridgeFixture+abiBridgeFixture, true); err != nil || len(blocked) != 0 {
		t.Fatalf("merged sites with the same edge: %v, %v", blocked, err)
	}
	indirect := strings.Replace(abiWideFixture, "00012200", "indirect", 1)
	const slot = "00012000\tindirect\t4\tcall at 00012004\n"
	if _, err := screen(indirect, slot, true); err != nil {
		t.Fatal(err)
	}
	for _, pair := range [][2]string{
		{"", abiBridgeFixture}, {both, ""}, {both, slot},
		{indirect, strings.Replace(slot, "00012004", "00012005", 1)},
		{both, strings.Replace(abiBridgeFixture, "\t4\t", "\t0\t", 1)},
		{abiPlainFixture + "bad row\n", abiBridgeFixture},
	} {
		if _, err := screen(pair[0], pair[1], true); err == nil {
			t.Errorf("accepted inconsistent tables %q", pair)
		}
	}
}
