package main

import (
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

const resultsHeader = "entry\tregister\tstatus\tcaller_count\tesp_delta_bytes"

type resultProof struct {
	directOnly bool
	returnsESP bool
	unknownESP bool
	delta      int64
}

// A missing file identifies a legacy export. A present file must agree
// with the ABI, including implicit EAX and any explicit post-RET ESP.
func readResults(export string, entries map[string][]string) (map[string]resultProof, error) {
	data, err := os.ReadFile(filepath.Join(export, "results.tsv"))
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	const header = resultsHeader + "\n"
	body, ok := strings.CutPrefix(string(data), header)
	if !ok || (body != "" && !strings.HasSuffix(body, "\n")) {
		return nil, fmt.Errorf("results.tsv: invalid header or line ending")
	}
	proofs := make(map[string]resultProof)
	var last string
	line := 1
	for body != "" {
		var proof resultProof
		var results []string
		for i, reg := range [...]string{"eax", "ecx", "edx", "ebx", "esi", "edi", "ebp", "esp"} {
			line++
			var row string
			row, body, _ = strings.Cut(body, "\n")
			col := strings.Split(row, "\t")
			if len(col) != 5 || !oxAddress(col[0]) || col[1] != reg {
				return nil, fmt.Errorf("results.tsv:%d: expected %s row", line, reg)
			}
			at, status, count, delta := col[0], col[2], col[3], col[4]
			if i == 0 {
				entry := entries[at]
				if at <= last || entry == nil || entry[1] == "skipped" {
					return nil, fmt.Errorf("results.tsv:%d: unexpected entry", line)
				}
				last = at
				results = strings.Split(entry[7], ",")
			}
			returned := reg == "eax" || slices.Contains(results, reg)
			if at != last || returned != (status == "returned") {
				return nil, fmt.Errorf("results.tsv:%d: entry or register ABI mismatch", line)
			}
			if reg == "esp" {
				if status == "unproven" && count == "" && delta == "" {
					proof.unknownESP = true
					continue
				}
				proof.returnsESP = returned
				if count != "" || (returned && delta != "") || (!returned && status != "restored") {
					return nil, fmt.Errorf("results.tsv:%d: invalid ESP contract", line)
				}
				if !returned {
					proof.delta, err = strconv.ParseInt(delta, 10, 64)
					if err != nil {
						return nil, fmt.Errorf("results.tsv:%d: invalid ESP delta", line)
					}
				}
				continue
			}
			if delta != "" || (count != "" && status != "dropped_all_callers_known") {
				return nil, fmt.Errorf("results.tsv:%d: unexpected register metadata", line)
			}
			switch status {
			case "returned", "unchanged":
			case "restored":
				// Conditional on private spill slots and the callee-save
				// convention, neither guaranteed at an indirect boundary.
				proof.directOnly = true
			case "dropped_all_callers_known":
				if _, err := strconv.ParseUint(count, 10, 64); err != nil {
					return nil, fmt.Errorf("results.tsv:%d: invalid caller count", line)
				}
				proof.directOnly = true
			default:
				return nil, fmt.Errorf("results.tsv:%d: invalid register status", line)
			}
		}
		proofs[last] = proof
	}
	for at, entry := range entries {
		if _, ok := proofs[at]; !ok && entry[1] != "skipped" {
			return nil, fmt.Errorf("results.tsv: missing register proof for %s", at)
		}
	}
	return proofs, nil
}
