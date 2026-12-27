package main

import (
	"fmt"
	"io"
	"os"
	"slices"
	"strconv"
	"strings"
)

// The pinned converter is approved for seven result words only. The public
// signature alone cannot establish that every host call in the body fits.
// Only accept the emitter's known spelling, including on lines with two calls.
func supportedDispatch(line string) bool {
	for {
		_, rest, found := strings.Cut(line, "dispatch_words")
		if !found {
			return true
		}
		if !strings.HasPrefix(rest, "::<7>(") {
			return false
		}
		line = rest
	}
}

// A file can contain many entries. Bound each scan by the next indexed
// declaration and read each file once, including callees outside discovery.
func screenDispatch(root *os.Root, index, entries map[string][]string) (map[string]string, map[string]bool, error) {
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
	var queue []string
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
				if !supportedDispatch(line) {
					unsupported[item.va] = true
					queue = append(queue, item.va)
					break
				}
			}
			end = item.line
		}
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
	return declarations, unsupported, nil
}
