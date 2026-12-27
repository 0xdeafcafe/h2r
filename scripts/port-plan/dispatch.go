package main

import (
	"fmt"
	"io"
	"os"
	"slices"
	"strconv"
	"strings"
)

// Match the exact inline frames accepted by Bridge::dispatch_frame. Width
// alone cannot distinguish a tail transfer or live x87 inputs.
func supportedDispatch(line string, wide bool) bool {
	for {
		_, rest, found := strings.Cut(line, "dispatch_words")
		if !found {
			return true
		}
		width, call, ok := strings.Cut(rest, ">(")
		if !ok || (width != "::<7" && !(wide && width == "::<39")) {
			return false
		}
		params, _, ok := abiFields("(" + call)
		if !ok || len(params) != 2 || !strings.HasPrefix(params[1], "&[") {
			return false
		}
		words, suffix, ok := abiFields(params[1][1:])
		if !ok || suffix != "" || len(words) < 10 {
			return false
		}
		if len(words) > 10 && words[10] != "0u32" && words[10] != "32u32" {
			return false
		}
		if width == "::<7" {
			if len(words) > 12 {
				return false
			}
		} else if len(words) != 47 || words[12] != "0x10000_u32" ||
			words[13] != words[4] || words[14] != "u32::MAX" {
			return false
		}
		line = rest
	}
}

// A file can contain many entries. Bound each scan by the next indexed
// declaration and read each file once, including callees outside discovery.
func screenDispatch(root *os.Root, index, entries map[string][]string, wide bool) (map[string]string, map[string]bool, error) {
	type start struct {
		va   string
		line int
	}
	files := map[string][]start{}
	for va, row := range index {
		line, _ := strconv.Atoi(row[4]) // joinExport validated the index.
		files[row[3]] = append(files[row[3]], start{va, line - 1})
	}
	declarations := map[string]string{}
	unsupported := map[string]bool{}
	for file, starts := range files {
		f, err := root.Open(file)
		if err != nil {
			return nil, nil, err
		}
		data, err := io.ReadAll(f)
		f.Close()
		if err != nil {
			return nil, nil, err
		}
		lines := strings.Split(string(data), "\n")
		slices.SortFunc(starts, func(a, b start) int { return a.line - b.line })
		end := len(lines)
		for i := len(starts) - 1; i >= 0; i-- {
			item := starts[i]
			if item.line >= len(lines) {
				return nil, nil, fmt.Errorf("%s: line beyond source", item.va)
			}
			if item.line == end {
				return nil, nil, fmt.Errorf("%s: duplicate declaration location", item.va)
			}
			body := lines[item.line:end]
			declarations[item.va] = strings.Join(body[:min(len(body), 32)], " ")
			for _, line := range body {
				if !supportedDispatch(line, wide) {
					unsupported[item.va] = true
					break
				}
			}
			end = item.line
		}
	}
	propagateUnsupported(entries, unsupported)
	return declarations, unsupported, nil
}

// Keep these holds across pin changes until original-byte replay clears
// the affected paths. A non-target can still run through a linked call.
func replayHolds(entries map[string][]string) map[string]bool {
	held := map[string]bool{
		// mask1 returned different XMM words from the image.
		"0002dba0": true, "0004dfa0": true, "0006ab90": true,
		"0008a460": true, "0008b2a0": true,
		// This body can resume through the host at its own block 0008893a.
		"00088750": true,
	}
	propagateUnsupported(entries, held)
	return held
}

func propagateUnsupported(entries map[string][]string, unsupported map[string]bool) {
	var queue []string
	for at := range unsupported {
		queue = append(queue, at)
	}
	// Linked Rust calls use the caller's bridge. Propagate backwards even
	// through cycles. Calls through a generated address are checked separately
	// by resolveHostTargets against the surviving candidates.
	callers := map[string][]string{}
	for va, row := range entries {
		if row[6] != "" {
			for callee := range strings.SplitSeq(row[6], ",") {
				callers[callee] = append(callers[callee], va)
			}
		}
	}
	for i := 0; i < len(queue); i++ {
		for _, caller := range callers[queue[i]] {
			if !unsupported[caller] {
				unsupported[caller] = true
				queue = append(queue, caller)
			}
		}
	}
}
