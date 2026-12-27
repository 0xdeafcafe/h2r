package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
)

const (
	discoveryFunctionsHeader = "entry\tmodule\tname\tbytes\tsection\tsource\twhy\tcallers\tslots\tinterior\trust\tgap_words\tgap_branches\tshape\tlabels"
	discoveryEdgesHeader     = "from\tkind\ttarget\towner"
)

type discoverySummary struct {
	Image      string `json:"image_sha256"`
	Keep       string `json:"keep_digest"`
	Emitted    *int   `json:"emitted"`
	GuestBytes *int   `json:"guest_bytes"`
	Named      *int   `json:"named"`
	Labelled   *int   `json:"labelled"`
}

// readInventory imports the reports of one `h2 graph discover` run. Every
// method starts "absent". Callees are the entries owning the targets of its
// transfer, held and table edges, itself excluded.
func readInventory(dir string) (*Inventory, error) {
	summary, err := discoveryReadSummary(dir)
	if err != nil {
		return nil, err
	}
	rows, err := oxTable(dir, "functions.tsv", discoveryFunctionsHeader)
	if err != nil {
		return nil, err
	}

	inv := &Inventory{Image: summary.Image, Keep: summary.Keep, Methods: make(map[string]*Method, len(rows))}
	total, named, labelled := 0, 0, 0
	for entry, row := range rows {
		size, err := strconv.Atoi(row[3])
		if err != nil || size < 0 || strconv.Itoa(size) != row[3] {
			return nil, fmt.Errorf("functions.tsv: %s: bad bytes %q", entry, row[3])
		}
		method := &Method{
			Entry: entry, Module: row[1], Name: row[2], Bytes: size,
			Section: row[4], Source: row[5], Status: "absent",
		}
		for _, list := range []struct {
			column int
			into   *[]string
		}{{7, &method.Callers}, {8, &method.Slots}, {9, &method.Interior}, {10, &method.Rust}} {
			if *list.into, err = discoveryAddresses(row[list.column]); err != nil {
				return nil, fmt.Errorf("functions.tsv: %s: %w", entry, err)
			}
		}
		total += size
		if row[2] != "" {
			named++
		}
		if row[14] != "" {
			labelled++
		}
		inv.Methods[entry] = method
	}
	for _, count := range []struct {
		name      string
		want, got int
	}{
		{"emitted", *summary.Emitted, len(rows)},
		{"guest_bytes", *summary.GuestBytes, total},
		{"named", *summary.Named, named},
		{"labelled", *summary.Labelled, labelled},
	} {
		if count.want != count.got {
			return nil, fmt.Errorf("summary.json: %s is %d, functions.tsv has %d", count.name, count.want, count.got)
		}
	}

	if err := discoveryEdges(dir, inv); err != nil {
		return nil, err
	}
	return inv, nil
}

func discoveryReadSummary(dir string) (*discoverySummary, error) {
	data, err := os.ReadFile(filepath.Join(dir, "summary.json"))
	if err != nil {
		return nil, err
	}
	var s discoverySummary
	if err := json.Unmarshal(data, &s); err != nil {
		return nil, fmt.Errorf("summary.json: %w", err)
	}
	if !discoveryHex(s.Image, 64) {
		return nil, fmt.Errorf("summary.json: bad image_sha256 %q", s.Image)
	}
	if !discoveryHex(s.Keep, 16) {
		return nil, fmt.Errorf("summary.json: bad keep_digest %q", s.Keep)
	}
	if s.Emitted == nil || s.GuestBytes == nil || s.Named == nil || s.Labelled == nil {
		return nil, fmt.Errorf("summary.json: missing emitted, guest_bytes, named or labelled")
	}
	return &s, nil
}

// discoveryEdges fills Callees. The callers it finds on the way must be the
// ones functions.tsv lists, which catches a cut or mismatched edges.tsv.
func discoveryEdges(dir string, inv *Inventory) error {
	jumps, err := oxTable(dir, "jump-targets.tsv", "entry")
	if err != nil && !os.IsNotExist(err) {
		return err
	}
	data, err := os.ReadFile(filepath.Join(dir, "edges.tsv"))
	if err != nil {
		return err
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if lines[0] != discoveryEdgesHeader {
		return fmt.Errorf("edges.tsv: unexpected header %q", lines[0])
	}

	seen := make(map[string]bool, len(lines))
	callers := map[string][]string{}
	for i, line := range lines[1:] {
		bad := func(what string) error { return fmt.Errorf("edges.tsv:%d: %s in %q", i+2, what, line) }
		row := strings.Split(line, "\t")
		if len(row) != 4 {
			return bad("want 4 columns")
		}
		from, kind, at, owner := row[0], row[1], row[2], row[3]
		if !oxAddress(from) || !oxAddress(at) || !oxAddress(owner) {
			return bad("bad address")
		}
		if seen[line] {
			return bad("duplicate")
		}
		seen[line] = true
		if inv.Methods[owner] == nil {
			return bad("unknown owner")
		}
		if kind == "stored" || kind == "held" || kind == "table" {
			inv.Methods[owner].AddressTaken = true
		}
		switch kind {
		case "stored", "rust":
			// The origin is a data slot or native code, not a caller.
		case "transfer", "held", "table":
			method := inv.Methods[from]
			if method == nil {
				return bad("unknown caller")
			}
			if from != owner {
				// A held instruction address can be a numeric constant. Keep the owner
				// below regardless, but only advertise an actual dispatcher entry.
				// Older discovery runs conservatively preserve every address.
				if kind == "table" || (kind == "held" && (jumps == nil || at == owner || jumps[at] != nil)) {
					method.References = append(method.References, at)
				}
				method.Callees = append(method.Callees, owner)
				callers[owner] = append(callers[owner], from)
			}
		default:
			return bad("unknown kind")
		}
	}

	for entry, method := range inv.Methods {
		slices.Sort(method.Callees)
		method.Callees = slices.Compact(method.Callees)
		found := callers[entry]
		slices.Sort(found)
		if !slices.Equal(method.Callers, slices.Compact(found)) {
			return fmt.Errorf("edges.tsv: %s: callers differ from functions.tsv", entry)
		}
	}
	return nil
}

// discoveryAddresses splits a comma list into sorted, distinct addresses.
func discoveryAddresses(list string) ([]string, error) {
	if list == "" {
		return nil, nil
	}
	addresses := strings.Split(list, ",")
	for _, address := range addresses {
		if !oxAddress(address) {
			return nil, fmt.Errorf("bad address %q", address)
		}
	}
	slices.Sort(addresses)
	return slices.Compact(addresses), nil
}

// discoveryHex reports whether s is n lowercase hex digits.
func discoveryHex(s string, n int) bool {
	return len(s) == n && strings.Trim(s, "0123456789abcdef") == ""
}
