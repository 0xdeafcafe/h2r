package main

import (
	"strings"
	"testing"
)

func TestWriteCoverage(t *testing.T) {
	entries := map[string][]string{
		"00001000": {"00001000", "emitted", "private::one"},
		"00002000": {"00002000", "bridged", "private::two"},
		"00003000": {"00003000", "bridged", "private::three"},
		"00004000": {"00004000", "emitted", "private::four"},
		"00005000": {"00005000", "skipped", "private skip diagnostic"},
		"00006000": {"00006000", "emitted", "private::six"},
		"00007000": {"00007000", "bridged", "private::seven"},
		"00008000": {"00008000", "bridged", "private::eight"},
	}
	rows := []string{
		"00001000\tinstalled\tprivate::one\t",
		"00002000\tretained\tprivate::two\tunresolved host call",
		"00003000\tinstalled\tprivate::three\t",
		"00004000\tretained\tprivate::four\tdiagnostic at 00004000 in private::four",
		"00007000\tretained\tprivate::seven\tno isolated return contract",
		"00008000\tretained\tprivate::eight\tunresolved host call",
	}
	want := "coverage candidates=8 generated=7 skipped=1 binding_candidates=6 installed=2 retained=4\n" +
		"coverage status=emitted exported=3 installed=1 retained=1 unlisted=1\n" +
		"coverage status=bridged exported=4 installed=1 retained=3 unlisted=0\n" +
		"coverage retained_reason=no_isolated_return_contract count=1\n" +
		"coverage retained_reason=other count=1\n" +
		"coverage retained_reason=unresolved_host_call count=2\n"

	for _, bindings := range []string{
		coverageBindingsHeader + "\n" + strings.Join(rows, "\n") + "\n",
		coverageBindingsHeader + "\n" + strings.Join([]string{rows[5], rows[4], rows[3], rows[2], rows[1], rows[0]}, "\n"),
	} {
		var report strings.Builder
		if err := writeCoverage(&report, entries, []byte(bindings)); err != nil {
			t.Fatal(err)
		}
		if got := report.String(); got != want {
			t.Errorf("coverage report:\n%s\nwant:\n%s", got, want)
		}
	}
}

func TestWriteCoverageEmpty(t *testing.T) {
	var report strings.Builder
	if err := writeCoverage(&report, nil, []byte(coverageBindingsHeader+"\n")); err != nil {
		t.Fatal(err)
	}
	want := "coverage candidates=0 generated=0 skipped=0 binding_candidates=0 installed=0 retained=0\n" +
		"coverage status=emitted exported=0 installed=0 retained=0 unlisted=0\n" +
		"coverage status=bridged exported=0 installed=0 retained=0 unlisted=0\n"
	if got := report.String(); got != want {
		t.Errorf("coverage report:\n%s\nwant:\n%s", got, want)
	}
}

func TestWriteCoverageRejectsBadLedger(t *testing.T) {
	entries := map[string][]string{
		"00001000": {"00001000", "emitted", "private::one"},
		"00002000": {"00002000", "skipped", "private diagnostic"},
	}
	const installed = "00001000\tinstalled\tprivate::one\t"
	for _, tc := range []struct {
		name, bindings string
	}{
		{"header", "entry\tstatus\n"},
		{"duplicate", coverageBindingsHeader + "\n" + installed + "\n" + installed},
		{"missing export", coverageBindingsHeader + "\n00003000\tinstalled\tprivate::three\t"},
		{"skipped export", coverageBindingsHeader + "\n00002000\tinstalled\tprivate::two\t"},
		{"missing reason", coverageBindingsHeader + "\n00001000\tretained\tprivate::one\t"},
		{"extra column", coverageBindingsHeader + "\n" + installed + "\textra"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var report strings.Builder
			err := writeCoverage(&report, entries, []byte(tc.bindings))
			if err == nil || report.Len() != 0 {
				t.Fatalf("report = %q, err = %v", report.String(), err)
			}
			if strings.Contains(err.Error(), "private") || strings.Contains(err.Error(), "0000") {
				t.Fatalf("error disclosed input details: %v", err)
			}
		})
	}
}
