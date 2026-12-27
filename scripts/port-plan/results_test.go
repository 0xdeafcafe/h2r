package main

import (
	"path/filepath"
	"strings"
	"testing"
)

func registerProofRows(entry, delta string) string {
	var rows strings.Builder
	for _, r := range []string{"eax", "ecx", "edx", "ebx", "esi", "edi", "ebp", "esp"} {
		status, bytes := "unchanged", ""
		switch r {
		case "eax":
			status = "returned"
		case "edx":
			status = "restored"
		case "esp":
			status, bytes = "restored", delta
		}
		rows.WriteString(entry + "\t" + r + "\t" + status + "\t\t" + bytes + "\n")
	}
	return rows.String()
}

func TestCallbackResultProof(t *testing.T) {
	fixture := func() *coverageInstall {
		c := coverageFixture()
		c.discovery["edges.tsv"] += "00400000\tstored\t00001000\t00001000\n"
		c.export["results.tsv"] = resultsHeader + "\n" + registerProofRows("00001000", "8") + registerProofRows("00003000", "4")
		return c
	}
	t.Run("preserved words across generated host call", func(t *testing.T) {
		c := fixture()
		c.export["bridges.tsv"] = "caller\ttarget\tcleanup_bytes\treason\n00001000\t00003000\t0\tcycle\n"
		discovery, export, tree, out := c.write(t)
		if err := generate(discovery, export, tree, out); err != nil {
			t.Fatal(err)
		}
		if strings.Count(coverageRead(t, filepath.Join(out, "bindings.tsv")), "\tinstalled\t") != 2 {
			t.Fatal("proved callback or its generated target was retained")
		}
	})
	t.Run("direct callers ignore edx", func(t *testing.T) {
		c := fixture()
		c.replace(t, c.export, "results.tsv", "edx\trestored\t\t", "edx\tdropped_all_callers_known\t0\t")
		c.retained(t, "incomplete callback results")
	})
	t.Run("wrong cleanup", func(t *testing.T) {
		c := fixture()
		c.replace(t, c.export, "results.tsv", "esp\trestored\t\t8", "esp\trestored\t\t4")
		c.retained(t, "stack delta mismatch")
	})
	for name, edit := range map[string][2]string{
		"missing function": {registerProofRows("00003000", "4"), ""},
		"missing register": {"00001000\tedx\trestored\t\t\n", ""},
		"duplicate":        {"edx\trestored", "ecx\trestored"},
		"extra result":     {"edx\trestored", "edx\treturned"},
		"missing EAX":      {"eax\treturned", "eax\tunchanged"},
		"unproved":         {"edx\trestored", "edx\tunknown"},
		"missing count":    {"edx\trestored", "edx\tdropped_all_callers_known"},
		"extra count":      {"edx\trestored\t\t", "edx\trestored\t2\t"},
		"missing delta":    {"esp\trestored\t\t8", "esp\trestored\t\t"},
		"misplaced delta":  {"edx\trestored\t\t", "edx\trestored\t\t4"},
	} {
		t.Run(name, func(t *testing.T) {
			c := fixture()
			c.replace(t, c.export, "results.tsv", edit[0], edit[1])
			c.refused(t, "results.tsv")
		})
	}
}
