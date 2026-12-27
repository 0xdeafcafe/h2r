package main

import (
	"fmt"
	"strings"
	"testing"
)

func unchangedXMM() string {
	var rows strings.Builder
	rows.WriteString(xmmHeader)
	for _, entry := range []string{"00001000", "00003000"} {
		for reg := 0; reg < 8; reg++ {
			for lane := 0; lane < 4; lane++ {
				fmt.Fprintf(&rows, "%s\txmm%d_%d\tunchanged\t\n", entry, reg, lane)
			}
		}
	}
	return rows.String()
}

func TestCallbackXMMProof(t *testing.T) {
	fixture := func() *coverageInstall {
		c := coverageFixture()
		c.discovery["edges.tsv"] += "00400000\tstored\t00001000\t00001000\n"
		c.export["results.tsv"] = resultsHeader + "\n" + registerProofRows("00001000", "8") + registerProofRows("00003000", "4")
		c.export["results-xmm.tsv"] = unchangedXMM()
		return c
	}
	const reason = "incomplete callback XMM results"
	t.Run("absent", func(t *testing.T) {
		c := fixture()
		delete(c.export, "results-xmm.tsv")
		c.retained(t, reason)
	})
	for _, test := range []struct{ lane, status, count, want string }{
		{"xmm3_0", "dropped_all_callers_known", "0", reason},
		{"xmm7_1", "restored", "", reason},
		{"xmm0_1", "unproven", "", "unproven XMM result"},
		{"xmm0_0", "returned", "", reason},
	} {
		t.Run(test.status, func(t *testing.T) {
			c := fixture()
			if test.status == "returned" {
				c.replace(t, c.export, "entries.tsv", oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup"}), oxRow(oxEntriesHeader, map[int]string{0: "00001000", 1: "bridged", 2: "game::lookup", 7: test.lane}))
				c.replace(t, c.export, "game.rs", "Result<u32, E>", "Result<(u32, u32), E>")
			}
			c.replace(t, c.export, "results-xmm.tsv", test.lane+"\tunchanged\t", test.lane+"\t"+test.status+"\t"+test.count)
			c.retained(t, test.want)
		})
	}
	for name, edit := range map[string][2]string{
		"header":         {"caller_count", "count"},
		"missing lane":   {"00001000\txmm0_0\tunchanged\t\n", ""},
		"duplicate lane": {"xmm7_3", "xmm7_2"},
		"wrong entry":    {"00001000", "00002000"},
		"wrong return":   {"unchanged", "returned"},
		"invalid status": {"unchanged", "unknown"},
		"invalid count":  {"unchanged\t", "dropped_all_callers_known\t-1"},
		"extra count":    {"unchanged\t", "restored\t0"},
		"missing count":  {"unchanged", "dropped_all_callers_known"},
		"missing LF":     {"00003000\txmm7_3\tunchanged\t\n", "00003000\txmm7_3\tunchanged\t"},
		"extra row":      {"00003000\txmm7_3\tunchanged\t\n", "00003000\txmm7_3\tunchanged\t\n\n"},
	} {
		t.Run(name, func(t *testing.T) {
			c := fixture()
			c.replace(t, c.export, "results-xmm.tsv", edit[0], edit[1])
			c.refused(t, "results-xmm.tsv")
		})
	}
}
