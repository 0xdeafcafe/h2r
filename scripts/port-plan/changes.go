package main

import (
	"bytes"
	"fmt"
	"maps"
	"slices"
)

// Compare emitted owners once by address. Symbol renames and changing export
// coverage do not retire code. A changed extent accounts for bytes only.
func changes(base, current *Inventory) ([]byte, []byte) {
	var rows, totals bytes.Buffer
	fmt.Fprintln(&rows, "entry\tchange\tmodule\tname\tbefore_bytes\tafter_bytes")
	fmt.Fprintln(&totals, "keep_digest\tfunctions\tguest_bytes\tremoved\tadded\tresized")
	entries := maps.Clone(base.Methods)
	maps.Copy(entries, current.Methods)
	var removed, added, resized, before, after int
	for _, addr := range slices.Sorted(maps.Keys(entries)) {
		old, next := base.Methods[addr], current.Methods[addr]
		var a, b int
		if old != nil {
			a = old.Bytes
			before += a
		}
		if next != nil {
			b = next.Bytes
			after += b
		}
		var change string
		switch {
		case next == nil:
			change = "removed"
			removed++
		case old == nil:
			change = "added"
			added++
		case a != b:
			change = "resized"
			resized++
		default:
			continue
		}
		m := entries[addr]
		fmt.Fprintf(&rows, "%s\t%s\t%s\t%s\t%d\t%d\n", addr, change, domain(m), m.Name, a, b)
	}
	fmt.Fprintf(&totals, "%s\t%d\t%d\t0\t0\t0\n", base.Keep, len(base.Methods), before)
	fmt.Fprintf(&totals, "%s\t%d\t%d\t%d\t%d\t%d\n", current.Keep, len(current.Methods), after, removed, added, resized)
	return rows.Bytes(), totals.Bytes()
}
