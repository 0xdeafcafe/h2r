package main

import (
	"fmt"
	"maps"
	"slices"
	"strings"
)

// Keep unconverted callees rooted so the graph delta counts only registered
// entries. A callback can also use an interior address, so preserve its
// precise target as well as the owning function.
func callbackReferences(inv *Inventory, installed map[string]bool) string {
	refs := map[string]bool{}
	for va := range installed {
		m := inv.Methods[va]
		for _, at := range slices.Concat(m.Callees, m.References) {
			if !installed[at] {
				refs[at] = true
			}
		}
	}
	var b strings.Builder
	for _, at := range slices.Sorted(maps.Keys(refs)) {
		fmt.Fprintf(&b, "0x%s,", at)
	}
	return b.String()
}
