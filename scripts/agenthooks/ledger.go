package main

// Git merge driver for the seam ledgers (crates/engine/sim-bridge/*-ledger.toml).
//
//	git config merge.ledger-min.driver 'sh scripts/agent-hook ledger-merge %O %A %B'
//
// Each `store = n` line is a ratchet ceiling that only falls, and every lane
// lowers its own lines, so both sides' edits conflict on every merge. This
// merges the text with `git merge-file --union` (comment edits from both sides
// are kept), then each table's `store = n` lines collapse to one at the lower
// count. A ceiling at or above the true count passes the ratchet test; bless it
// down to the measured count after the merge:
//
//	SEAM_LEDGER_BLESS=1 cargo xtask test -p sim-bridge -E 'test(seam_ratchet)'
//
// A side that raised a count loses to the lower one, so the ratchet test fails
// and names it: a raise stays a reviewed change.

import (
	"os"
	"os/exec"
	"regexp"
	"strconv"
	"strings"
)

var (
	ledgerLineRe  = regexp.MustCompile(`^(\s*([a-z_]+)\s*=\s*)(\d+)\s*$`)
	ledgerHeadRe  = regexp.MustCompile(`^\s*\[([a-z_]+)\]\s*$`)
	ledgerBlankRe = regexp.MustCompile(`^(\s*([a-z_]+)\s*=\s*)@\s*$`)
)

type ledgerKey struct{ table, store string }

func splitLines(text string) []string {
	text = strings.TrimSuffix(text, "\n")
	if text == "" {
		return nil
	}
	lines := strings.Split(text, "\n")
	for i, l := range lines {
		lines[i] = strings.TrimSuffix(l, "\r")
	}
	return lines
}

// ledgerCounts is each table's `store = n` lines.
func ledgerCounts(text string) map[ledgerKey]int {
	out := map[ledgerKey]int{}
	table, have := "", false
	for _, line := range splitLines(text) {
		if h := ledgerHeadRe.FindStringSubmatch(line); h != nil {
			table, have = h[1], true
		} else if m := ledgerLineRe.FindStringSubmatch(line); m != nil && have {
			n, _ := strconv.Atoi(m[3])
			out[ledgerKey{table, m[2]}] = n
		}
	}
	return out
}

// ledgerBlank is `text` with every count replaced by `@`.
func ledgerBlank(text string) string {
	lines := splitLines(text)
	for i, l := range lines {
		if m := ledgerLineRe.FindStringSubmatch(l); m != nil {
			lines[i] = m[1] + "@"
		}
	}
	return strings.Join(lines, "\n") + "\n"
}

// ledgerCollapse merges the blanked text and puts the lower count back.
func ledgerCollapse(merged string, ours, theirs map[ledgerKey]int) string {
	var out []string
	table, have := "", false
	for _, line := range splitLines(merged) {
		if h := ledgerHeadRe.FindStringSubmatch(line); h != nil {
			table, have = h[1], true
		} else if m := ledgerBlankRe.FindStringSubmatch(line); m != nil && have {
			key := ledgerKey{table, m[2]}
			o, oOK := ours[key]
			t, tOK := theirs[key]
			switch {
			case oOK && tOK:
				line = m[1] + strconv.Itoa(min(o, t))
			case oOK:
				line = m[1] + strconv.Itoa(o)
			case tOK:
				line = m[1] + strconv.Itoa(t)
			default:
				panic("ledger line with no count on either side: " + key.store)
			}
		}
		out = append(out, line)
	}
	return strings.Join(out, "\n") + "\n"
}

func ledgerMerge(base, ours, theirs string) error {
	texts := [3][]byte{}
	for i, p := range []string{base, ours, theirs} {
		b, err := os.ReadFile(p)
		if err != nil {
			return err
		}
		texts[i] = b
	}
	o, t := ledgerCounts(string(texts[1])), ledgerCounts(string(texts[2]))
	names := [3]string{base + ".ledger-blank", ours + ".ledger-blank", theirs + ".ledger-blank"}
	for i, n := range names {
		if err := os.WriteFile(n, []byte(ledgerBlank(string(texts[i]))), 0o644); err != nil {
			return err
		}
	}
	defer func() {
		for _, n := range names {
			os.Remove(n)
		}
	}()
	// The numbers are blanked, so only real comment edits can conflict;
	// --union keeps both sides of those. A nonzero exit still prints the
	// merge, as the Python driver ignored it too.
	merged, _ := exec.Command("git", "merge-file", "-p", "--union", names[1], names[0], names[2]).Output()
	return os.WriteFile(ours, []byte(ledgerCollapse(string(merged), o, t)), 0o644)
}
