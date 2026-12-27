package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

const abiCallsHeader = "entry\tsite\ttarget\tkind\targuments\tresults\twords\tcleanup\tlane_mask\tregister_mask\tflags\treturn_slot_is_esp\tcount"

// Match Bridge::dispatch_frame. Width alone cannot distinguish a tail
// transfer, an x87 value or a partially populated set of XMM words.
func supportedABICall(row []string, wide bool) bool {
	if row[3] != "call" {
		return false
	}
	if _, err := strconv.ParseUint(row[7], 10, 16); err != nil {
		return false
	}
	mask := row[9] == "00000000" || row[9] == "00000020"
	switch row[6] {
	case "plain":
		return row[5] == "7" && row[8] == "" && row[10] == "" && row[11] == "" &&
			((row[4] == "10" && row[9] == "") || ((row[4] == "11" || row[4] == "12") && mask))
	case "wide":
		return wide && row[4] == "47" && row[5] == "39" && mask &&
			row[8] == "ffffffff" && row[10] == "00010000" && row[11] == "yes"
	}
	return false
}

// A bridge records a site only for indirect calls. Duplicated code paths
// can merge in the emitter, so join the edge sets, not their row counts.
type abiEdge struct {
	caller, target, cleanup, indirectSite string
}

func screenABICalls(export string, entries map[string][]string, wide bool) (map[string]bool, error) {
	data, err := os.ReadFile(filepath.Join(export, "abi-calls.tsv"))
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != abiCallsHeader {
		return nil, fmt.Errorf("abi-calls.tsv: unexpected header")
	}
	unsupported := make(map[string]bool)
	edges := make(map[abiEdge]bool)
	for i, line := range lines[1:] {
		r := strings.Split(line, "\t")
		if len(r) != 13 || !oxAddress(r[0]) || (r[1] != "unknown" && !oxAddress(r[1])) ||
			(r[2] != "indirect" && !oxAddress(r[2])) {
			return nil, fmt.Errorf("abi-calls.tsv:%d: invalid call", i+2)
		}
		count, err := strconv.ParseUint(r[12], 10, 64)
		if owner := entries[r[0]]; err != nil || count == 0 || owner == nil || owner[1] != "bridged" {
			return nil, fmt.Errorf("abi-calls.tsv:%d: invalid count or caller %s", i+2, r[0])
		}
		edge := abiEdge{caller: r[0], target: r[2], cleanup: r[7]}
		if r[2] == "indirect" {
			edge.indirectSite = r[1]
		}
		edges[edge] = false
		if !supportedABICall(r, wide) {
			unsupported[r[0]] = true
		}
	}

	data, err = os.ReadFile(filepath.Join(export, "bridges.tsv"))
	if err != nil {
		return nil, err
	}
	lines = strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != "caller\ttarget\tcleanup_bytes\treason" {
		return nil, fmt.Errorf("bridges.tsv: unexpected header")
	}
	for i, line := range lines[1:] {
		r := strings.Split(line, "\t")
		if len(r) != 4 {
			return nil, fmt.Errorf("bridges.tsv:%d: invalid bridge", i+2)
		}
		edge := abiEdge{caller: r[0], target: r[1], cleanup: r[2]}
		if r[1] == "indirect" {
			site, ok := strings.CutPrefix(r[3], "call at ")
			if !ok || !oxAddress(site) {
				return nil, fmt.Errorf("bridges.tsv:%d: invalid indirect site", i+2)
			}
			edge.indirectSite = site
		}
		if _, ok := edges[edge]; !ok {
			return nil, fmt.Errorf("bridges.tsv:%d: no ABI call for %+v", i+2, edge)
		}
		edges[edge] = true
	}
	for edge, found := range edges {
		if !found {
			return nil, fmt.Errorf("abi-calls.tsv: no bridge for %+v", edge)
		}
	}

	propagateUnsupported(entries, unsupported)
	return unsupported, nil
}
