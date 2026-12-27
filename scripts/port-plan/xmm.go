package main

import (
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

const xmmHeader = "entry\tlane\tstatus\tcaller_count\n"

type xmmProof struct {
	unchanged bool
	unproven  bool
}

// WordHost carries only integer results. An absent ledger cannot certify an
// indirect call, even when the function explicitly returns every GPR.
func readXMMResults(export string, entries map[string][]string) (map[string]xmmProof, error) {
	data, err := os.ReadFile(filepath.Join(export, "results-xmm.tsv"))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	body, ok := strings.CutPrefix(string(data), xmmHeader)
	if !ok {
		return nil, fmt.Errorf("results-xmm.tsv: invalid header")
	}
	var lanes [32]string
	for i := range lanes {
		lanes[i] = fmt.Sprintf("xmm%d_%d", i/4, i%4)
	}
	proofs := make(map[string]xmmProof)
	line := 1
	for _, at := range slices.Sorted(maps.Keys(entries)) {
		entry := entries[at]
		if entry[1] == "skipped" {
			continue
		}
		extra := strings.Split(entry[7], ",")
		proof := xmmProof{unchanged: true}
		for _, lane := range lanes {
			line++
			row, rest, found := strings.Cut(body, "\n")
			body = rest
			cols := strings.Split(row, "\t")
			if !found || len(cols) != 4 || cols[0] != at || cols[1] != lane {
				return nil, fmt.Errorf("results-xmm.tsv:%d: expected %s %s", line, at, lane)
			}
			status, count := cols[2], cols[3]
			if (status == "returned") != slices.Contains(extra, lane) {
				return nil, fmt.Errorf("results-xmm.tsv:%d: lane ABI mismatch", line)
			}
			if status != "dropped_all_callers_known" && count != "" {
				return nil, fmt.Errorf("results-xmm.tsv:%d: unexpected caller count", line)
			}
			switch status {
			case "unchanged":
				continue
			case "returned", "restored":
			case "unproven":
				proof.unproven = true
			case "dropped_all_callers_known":
				if _, err := strconv.ParseUint(count, 10, 64); err != nil {
					return nil, fmt.Errorf("results-xmm.tsv:%d: invalid caller count", line)
				}
			default:
				return nil, fmt.Errorf("results-xmm.tsv:%d: unknown status", line)
			}
			proof.unchanged = false
		}
		proofs[at] = proof
	}
	if body != "" {
		return nil, fmt.Errorf("results-xmm.tsv: unexpected trailing rows")
	}
	return proofs, nil
}
