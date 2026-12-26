package main

import (
	"fmt"
	"maps"
	"slices"
	"strings"
)

// An exported function may pass a callback to another subsystem even
// without calling it. Retain the exact address (which can be an interior
// target) unless that address is itself registered in this family.
func callbackReferences(inv *Inventory, installed map[string]bool) string {
	refs := map[string]bool{}
	for va := range installed {
		for _, at := range inv.Methods[va].References {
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
