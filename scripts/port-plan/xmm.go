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
const laneAccessHeader = "entry\treads\twrites"

// Original instruction analysis may include skipped addresses and omit
// unknown callees. Use it only to contradict a claim of no writes.
func laneWrites(export string) (map[string]uint32, error) {
	rows, err := oxTable(export, "lane-access.tsv", laneAccessHeader)
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	writes := make(map[string]uint32, len(rows))
	for entry, row := range rows {
		if !oxAddress(row[1]) || !oxAddress(row[2]) {
			return nil, fmt.Errorf("lane-access.tsv: invalid mask at %s", entry)
		}
		mask, _ := strconv.ParseUint(row[2], 16, 32)
		writes[entry] = uint32(mask)
	}
	return writes, nil
}

type xmmProof struct {
	unchanged bool
	unproven  bool
	hostMask  uint32
	// Every lane is explicit, left by the host or proved untouched.
	cpuComplete bool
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
	writes, err := laneWrites(export)
	if err != nil {
		return nil, err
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
		proof := xmmProof{unchanged: true, cpuComplete: true}
		for bit, lane := range lanes {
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
				if writes[at]&(1<<bit) != 0 {
					return nil, fmt.Errorf("results-xmm.tsv:%d: %s %s unchanged but lane-access.tsv reports a possible write", line, at, lane)
				}
				continue
			case "returned":
			case "host":
				if entry[1] != "bridged" {
					return nil, fmt.Errorf("results-xmm.tsv:%d: host lane without bridge", line)
				}
				proof.hostMask |= 1 << bit
			case "restored":
				proof.cpuComplete = false
			case "unproven":
				proof.cpuComplete = false
				proof.unproven = true
			case "dropped_all_callers_known":
				proof.cpuComplete = false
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
