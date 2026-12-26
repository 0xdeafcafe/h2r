package main

import (
	"fmt"
	"path/filepath"
	"strings"
	"testing"
)

const verifyTestBindings = verifyBindingsHeader + "\n" +
	"00001000\tinstalled\tprivate_symbol\t\n" +
	"00002000\tretained\tprivate_symbol\tprivate_reason\n"

func verifyTestDiscovery(keep string, entries ...string) map[string]string {
	return map[string]string{
		"summary.json": fmt.Sprintf(
			`{"image_sha256":%q,"keep_digest":%q,"emitted":%d,"guest_bytes":%d,"named":%d,"labelled":0}`,
			strings.Repeat("ab", 32), keep, len(entries), 10*len(entries), len(entries)),
		"functions.tsv": discoveryFunctionsHeader + "\n" + strings.Join(entries, ""),
		"edges.tsv":     discoveryEdgesHeader + "\n",
	}
}

func TestVerifyBindings(t *testing.T) {
	const (
		keptBefore = "0123456789abcdef"
		keptAfter  = "fedcba9876543210"
		installed  = "00001000\tprivate_module\tprivate_symbol\t10\t.text\tCall\tx\t\t\t\t\t\t\t\t\n"
		retained   = "00002000\tprivate_module\tprivate_symbol\t10\t.text\tCall\tx\t\t\t\t\t\t\t\t\n"
		collateral = "00003000\tprivate_module\tprivate_symbol\t10\t.text\tCall\tx\t\t\t\t\t\t\t\t\n"
		added      = "00004000\tprivate_module\tprivate_symbol\t10\t.text\tCall\tx\t\t\t\t\t\t\t\t\n"
	)
	before := discoveryWrite(t, verifyTestDiscovery(keptBefore, installed, retained, collateral))
	for _, tc := range []struct {
		name, file, old, new, want, output string
		after                              []string
	}{
		{name: "verified with collateral", after: []string{retained}, output: "Verified 1 installed and 1 retained bindings: 3 -> 1 emitted entries, 2 removed (20 guest bytes), including 1 collateral (10 guest bytes)\n"},
		{name: "verified without collateral", after: []string{retained, collateral}, output: "Verified 1 installed and 1 retained bindings: 3 -> 2 emitted entries, 1 removed (10 guest bytes), including 0 collateral (0 guest bytes)\n"},
		{name: "same report", after: []string{installed, retained, collateral}, file: "summary.json", old: keptAfter, new: keptBefore, want: "1 installed entries still emitted"},
		{name: "wrong image", after: []string{retained}, file: "summary.json", old: strings.Repeat("ab", 32), new: strings.Repeat("cd", 32), want: "image identities differ"},
		{name: "unchanged digest", after: []string{retained}, file: "summary.json", old: keptAfter, new: keptBefore, want: "same keep digest"},
		{name: "retained removed", after: nil, want: "1 retained entries missing"},
		{name: "added entry", after: []string{retained, added}, want: "1 added entries"},
		{name: "resized entry", after: []string{strings.Replace(retained, "\t10\t", "\t9\t", 1)}, file: "summary.json", old: `"guest_bytes":10`, new: `"guest_bytes":9`, want: "1 resized entries"},
		{name: "unknown binding", after: []string{retained}, file: "ledger.tsv", old: "00001000", new: "00009000", want: "1 entries absent from before discovery"},
		{name: "unknown status", after: []string{retained}, file: "ledger.tsv", old: "\tinstalled\t", new: "\tprivate_status\t", want: "1 invalid statuses"},
		{name: "duplicate binding", after: []string{retained}, file: "ledger.tsv", old: "00002000", new: "00001000", want: "validate bindings.tsv"},
		{name: "no installs", after: []string{retained}, file: "ledger.tsv", old: verifyTestBindings, new: verifyBindingsHeader + "\n", want: "no installed entries"},
		{name: "invalid discovery", after: []string{retained}, file: "functions.tsv", old: "00002000", new: "private_address", want: "validate after discovery"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			files := verifyTestDiscovery(keptAfter, tc.after...)
			files["ledger.tsv"] = verifyTestBindings
			if tc.file != "" {
				files[tc.file] = strings.Replace(files[tc.file], tc.old, tc.new, 1)
			}
			after := discoveryWrite(t, files)
			var output strings.Builder
			err := verifyBindingsTo(&output, before, after, filepath.Join(after, "ledger.tsv"))
			if output.String() != tc.output {
				t.Fatalf("output %q, want %q", output.String(), tc.output)
			}
			if tc.want == "" {
				if err != nil {
					t.Fatal(err)
				}
				return
			}
			if err == nil || !strings.Contains(err.Error(), tc.want) {
				t.Fatalf("got %v, want an error containing %q", err, tc.want)
			}
			if strings.Contains(err.Error(), "private_") || strings.Contains(err.Error(), after) ||
				strings.Contains(err.Error(), "00001000") || strings.Contains(err.Error(), "00009000") {
				t.Fatalf("diagnostic disclosed input data: %v", err)
			}
		})
	}
}
