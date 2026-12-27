package main

import (
	"path/filepath"
	"strings"
	"testing"
)

func TestDispatchWidths(t *testing.T) {
	const call = "host.dispatch_words::<7>(target, args)?;"
	for _, line := range []string{"", call, call + call} {
		if !supportedDispatch(line) {
			t.Errorf("refused %q", line)
		}
	}
	for _, width := range []string{"0", "6", "10", "13", "39", "42", "70", "N"} {
		if supportedDispatch(call + "host.dispatch_words::<" + width + ">(target, args)?;") {
			t.Errorf("accepted width %s", width)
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
		c.replace(t, c.export, "game.rs", "\npub fn plain", " host.dispatch_words::<7>(target, args)?; }\npub fn plain")
		discovery, export, tree, out := c.write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		if ledger := coverageRead(t, filepath.Join(out, "bindings.tsv")); !strings.Contains(ledger, "00001000\tinstalled\t") {
			t.Fatal(ledger)
		}
	})
}
