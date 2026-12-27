package main

import (
	"fmt"
	"io"
	"maps"
	"os"
	"slices"
	"strings"
)

const coverageBindingsHeader = "entry\tstatus\tsymbol\treason"

type coverageCounts struct {
	exported  int
	installed int
	retained  int
}

func printCoverage(entries map[string][]string, bindings []byte) error {
	return writeCoverage(os.Stdout, entries, bindings)
}

// An entry without a binding row has no recorded install decision.
// Only a fresh discovery comparison can measure graph removals.
func writeCoverage(out io.Writer, entries map[string][]string, bindings []byte) error {
	counts := map[string]*coverageCounts{
		"emitted": {},
		"bridged": {},
	}
	skipped := 0
	for _, entry := range entries {
		if len(entry) < 2 {
			return fmt.Errorf("entries.tsv: invalid coverage row")
		}
		if entry[1] == "skipped" {
			skipped++
			continue
		}
		count := counts[entry[1]]
		if count == nil {
			return fmt.Errorf("entries.tsv: unsupported coverage status")
		}
		count.exported++
	}

	lines := strings.Split(strings.TrimSuffix(string(bindings), "\n"), "\n")
	if lines[0] != coverageBindingsHeader {
		return fmt.Errorf("bindings.tsv: unexpected coverage header")
	}
	seen := make(map[string]bool, len(lines)-1)
	reasons := map[string]int{}
	for i, line := range lines[1:] {
		row := strings.Split(line, "\t")
		if len(row) != 4 || !oxAddress(row[0]) {
			return fmt.Errorf("bindings.tsv:%d: invalid coverage row", i+2)
		}
		if seen[row[0]] {
			return fmt.Errorf("bindings.tsv:%d: duplicate entry", i+2)
		}
		seen[row[0]] = true
		entry := entries[row[0]]
		if len(entry) < 2 || counts[entry[1]] == nil {
			return fmt.Errorf("bindings.tsv:%d: entry has no generated export", i+2)
		}
		count := counts[entry[1]]
		switch {
		case row[1] == "installed" && row[3] == "":
			count.installed++
		case row[1] == "retained" && row[3] != "":
			count.retained++
			reasons[coverageRetainedReason(row[3])]++
		default:
			return fmt.Errorf("bindings.tsv:%d: inconsistent coverage status or reason", i+2)
		}
	}

	emitted, bridged := counts["emitted"], counts["bridged"]
	var report strings.Builder
	fmt.Fprintf(&report, "coverage candidates=%d generated=%d skipped=%d binding_candidates=%d installed=%d retained=%d\n",
		len(entries), emitted.exported+bridged.exported, skipped, len(seen),
		emitted.installed+bridged.installed, emitted.retained+bridged.retained)
	for _, status := range []string{"emitted", "bridged"} {
		count := counts[status]
		fmt.Fprintf(&report, "coverage status=%s exported=%d installed=%d retained=%d unlisted=%d\n",
			status, count.exported, count.installed, count.retained, count.exported-count.installed-count.retained)
	}
	for _, reason := range slices.Sorted(maps.Keys(reasons)) {
		fmt.Fprintf(&report, "coverage retained_reason=%s count=%d\n", reason, reasons[reason])
	}
	_, err := io.WriteString(out, report.String())
	return err
}

// Publish only the installer's fixed reason categories. Future diagnostics
// can contain details that belong in the private ledger.
func coverageRetainedReason(reason string) string {
	switch reason {
	case "original replay hold", "unsupported machine context", "x87 entry state",
		"entry cleanup mismatch or unknown", "entry lane mask mismatch", "unsupported argument location",
		"unsupported context position", "unsupported result location", "unsupported argument type",
		"unsupported result type or order", "unsupported context-free result", "unknown entry contract",
		"unsupported error bound", "host lanes require structured ABI", "invalid host lane contract":
		return strings.ReplaceAll(reason, " ", "_")
	case "outside host-free subset", "missing or inconsistent index", "no isolated return contract", "unresolved host call",
		"incomplete callback results", "stack delta mismatch", "unproven stack delta",
		"incomplete callback XMM results", "unproven XMM result", "unsupported host dispatch width",
		"unknown declaration", "unknown argument", "unknown result register", "unknown return type":
		return strings.ReplaceAll(reason, " ", "_")
	default:
		return "other"
	}
}
