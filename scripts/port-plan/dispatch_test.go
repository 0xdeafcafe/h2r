package main

import (
	"path/filepath"
	"strings"
	"testing"
)

const plainCall = "host.dispatch_words::<7>(target, &[a,b,c,d,stack,bp,si,di,ret,pop])?;"

func TestReplayHoldFollowsLinkedCallsThroughNonTargets(t *testing.T) {
	held := replayHolds(map[string][]string{
		"00012000": {6: "00012010"},
		"00012010": {6: "00012000,0006ab90"},
		"0006ab90": {6: "00012020"},
		"00012020": {6: ""},
	})
	for _, entry := range []string{"00012000", "00012010", "0006ab90", "0002dba0", "00088750"} {
		if !held[entry] {
			t.Errorf("missing hold on %s", entry)
		}
	}
	if held["00012020"] {
		t.Error("hold spread to independent callee")
	}
}

func TestDispatchWidths(t *testing.T) {
	const call = plainCall
	for _, line := range []string{"", call, call + call} {
		if !supportedDispatch(line, false) {
			t.Errorf("refused %q", line)
		}
	}
	for _, width := range []string{"0", "6", "10", "13", "39", "42", "70", "N"} {
		if supportedDispatch(call+"host.dispatch_words::<"+width+">(target, args)?;", true) {
			t.Errorf("accepted width %s", width)
		}
	}
}

func TestCompleteXMMFrame(t *testing.T) {
	wide := "host.dispatch_words::<39>(target, &[a,b,c,d,stack,bp,si,di,ret,pop,0u32,0u32,0x10000_u32,stack,u32::MAX" + strings.Repeat(",lane", 32) + "])?;"
	if !supportedDispatch(plainCall+wide, true) || supportedDispatch(wide, false) {
		t.Fatal("only allow complete frames with both result ledgers")
	}
	for _, invalid := range []string{
		strings.Replace(wide, "u32::MAX", "0xffff_u32", 1),
		strings.Replace(wide, "0x10000", "0x30000", 1),
		strings.Replace(wide, "0x10000", "0x10001", 1),
		strings.Replace(wide, "stack", "other", 1),
		strings.Replace(wide, ",lane", "", 1),
		strings.Replace(wide, "0u32,", "1u32,", 1),
		strings.Replace(plainCall, "pop]", "pop,0u32,0u32,0x20000_u32,stack]", 1),
	} {
		if supportedDispatch(wide+invalid, true) {
			t.Errorf("accepted %s", invalid)
		}
	}
}

func TestInstallDispatchWidth(t *testing.T) {
	const reason = "unsupported host dispatch width"
	if got := coverageRetainedReason(reason); got != "unsupported_host_dispatch_width" {
		t.Fatal(got)
	}
	t.Run("past signature window", func(t *testing.T) {
		c := coverageFixture()
		c.replace(t, c.export, "game.rs", "\npub fn plain", strings.Repeat("\n", 40)+
			"host.dispatch_words::<39>(target, args)?; }\npub fn plain")
		c.replace(t, c.export, "index.tsv", "game.rs\t2\t", "game.rs\t42\t")
		c.retained(t, reason)
	})
	t.Run("transitive outside discovery", func(t *testing.T) {
		c := coverageFixture()
		c.replace(t, c.export, "entries.tsv",
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}),
			oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup", 6: "00005000"}))
		c.export["entries.tsv"] += oxRow(oxEntriesHeader, map[int]string{0: "00005000", 1: "bridged", 2: "nested", 6: "00006000"}) + "\n" +
			oxRow(oxEntriesHeader, map[int]string{0: "00006000", 1: "bridged", 2: "wide"}) + "\n"
		c.export["index.tsv"] += "00005000\tnested\tgame\tnested.rs\t1\t00006000\n00006000\twide\tgame\tnested.rs\t2\t\n"
		c.export["nested.rs"] = "pub fn nested() { wide() }\npub fn wide() { host.dispatch_words::<42>(target, args)?; }"
		c.export["bridges.tsv"] += "00006000\t00004000\t8\tcycle\n"
		c.retained(t, reason)
	})
	t.Run("seven words", func(t *testing.T) {
		c := coverageFixture()
		c.replace(t, c.export, "game.rs", "\npub fn plain", " "+plainCall+" }\npub fn plain")
		discovery, export, tree, out := c.write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		if ledger := coverageRead(t, filepath.Join(out, "bindings.tsv")); !strings.Contains(ledger, "00001000\tinstalled\t") {
			t.Fatal(ledger)
		}
	})
}
