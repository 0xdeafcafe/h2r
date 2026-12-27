package main

import (
	"fmt"
	"io"
	"os"
	"path/filepath"
)

const verifyBindingsHeader = "entry\tstatus\tsymbol\treason"

// verifyBindings checks the generated ledger against actual emitted entries.
func verifyBindings(before, after, bindings string) error {
	return verifyBindingsTo(os.Stdout, before, after, bindings)
}

func verifyBindingsTo(out io.Writer, before, after, bindings string) error {
	if before == "" || after == "" || bindings == "" {
		return fmt.Errorf("binding verification requires before and after discovery directories and a bindings file")
	}
	base, err := readInventory(before)
	if err != nil {
		return fmt.Errorf("cannot read or validate before discovery (summary.json, functions.tsv, edges.tsv)")
	}
	current, err := readInventory(after)
	if err != nil {
		return fmt.Errorf("cannot read or validate after discovery (summary.json, functions.tsv, edges.tsv)")
	}
	if base.Image != current.Image {
		return fmt.Errorf("before and after discovery image identities differ")
	}

	rows, err := oxTable(filepath.Dir(bindings), filepath.Base(bindings), verifyBindingsHeader)
	if err != nil {
		return fmt.Errorf("cannot read or validate bindings.tsv")
	}
	var installed, retained, installedLive, retainedLost, unknown, badStatus int
	for entry, row := range rows {
		_, wasLive := base.Methods[entry]
		_, isLive := current.Methods[entry]
		if !wasLive {
			unknown++
		}
		switch row[1] {
		case "installed":
			installed++
			if isLive {
				installedLive++
			}
		case "retained":
			retained++
			if wasLive && !isLive {
				retainedLost++
			}
		default:
			badStatus++
		}
	}
	if unknown != 0 || badStatus != 0 {
		return fmt.Errorf("invalid bindings: %d entries absent from before discovery, %d invalid statuses", unknown, badStatus)
	}
	if installed == 0 {
		return fmt.Errorf("bindings.tsv contains no installed entries")
	}

	var removed, removedBytes, collateral, collateralBytes, added, resized int
	for entry, method := range base.Methods {
		if next := current.Methods[entry]; next != nil {
			if method.Bytes != next.Bytes {
				resized++
			}
			continue
		}
		removed++
		removedBytes += method.Bytes
		// Pruning can also drop callees made unreachable by a replacement.
		if rows[entry] == nil {
			collateral++
			collateralBytes += method.Bytes
		}
	}
	for entry := range current.Methods {
		if base.Methods[entry] == nil {
			added++
		}
	}
	if installedLive != 0 || retainedLost != 0 || added != 0 || resized != 0 {
		return fmt.Errorf("binding verification failed: %d installed entries still emitted, %d retained entries missing, %d added entries, %d resized entries",
			installedLive, retainedLost, added, resized)
	}
	if base.Keep == current.Keep {
		return fmt.Errorf("before and after discovery have the same keep digest despite %d removed entries", removed)
	}

	_, err = fmt.Fprintf(out, "Verified %d installed and %d retained bindings: %d -> %d emitted entries, %d removed (%d guest bytes), including %d collateral (%d guest bytes)\n",
		installed, retained, len(base.Methods), len(current.Methods), removed, removedBytes, collateral, collateralBytes)
	return err
}
