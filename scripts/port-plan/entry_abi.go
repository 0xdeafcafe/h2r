package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

const entryABIHeader = "entry\tform\treason\tsymbol\tcontext\tconvention\targuments\tstack_arguments\tresults\tlanes_in\tlanes_out\tx87_in\tx87_out\tcleanup\tflags\tby_address\tfallible\terror_bounds\tcontext_position"

// Only exports predating both files use the source reader. Never combine a
// declaration from one interface with call frames from another.
func readEntryABI(dir string, entries map[string][]string) (map[string][]string, error) {
	rows, err := oxTable(dir, "abi.tsv", entryABIHeader)
	if os.IsNotExist(err) {
		if _, err := os.Stat(filepath.Join(dir, "abi-calls.tsv")); os.IsNotExist(err) {
			return nil, nil
		}
		return nil, fmt.Errorf("abi-calls.tsv without abi.tsv")
	}
	if err != nil {
		return nil, err
	}
	if len(rows) != len(entries) {
		return nil, fmt.Errorf("abi.tsv: incomplete entry set")
	}
	for at, r := range rows {
		entry := entries[at]
		if entry == nil || r[1] != entry[1] {
			return nil, fmt.Errorf("abi.tsv: form mismatch at %s", at)
		}
		if r[1] == "skipped" {
			continue
		}
		if r[3] != entry[2] || !symbolPath.MatchString(r[3]) {
			return nil, fmt.Errorf("abi.tsv: symbol mismatch at %s", at)
		}
		var results []string
		for field := range strings.SplitSeq(r[8], ",") {
			name, _, _ := strings.Cut(field, ":")
			results = append(results, name)
		}
		if len(results) == 0 || results[0] != "eax" || strings.Join(results[1:], ",") != entry[7] {
			return nil, fmt.Errorf("abi.tsv: result order mismatch at %s", at)
		}
	}
	return rows, nil
}

func laneIndex(loc string) (int, bool) {
	if len(loc) != 6 || loc[:3] != "xmm" || loc[3] < '0' || loc[3] > '7' || loc[4] != '_' || loc[5] < '0' || loc[5] > '3' {
		return 0, false
	}
	return 4*int(loc[3]-'0') + int(loc[5]-'0'), true
}

// Locations, never parameter spellings, determine guest inputs. Take one
// snapshot before borrowing the bridge. Commit outputs only after success.
func entryInvocation(r []string, pop uint64, hostMask uint32) (string, error) {
	if r[13] != strconv.FormatUint(pop, 10) || (pop == 0 && r[5] != "cdecl") || (pop != 0 && r[5] != "stdcall") {
		return "", fmt.Errorf("entry cleanup mismatch or unknown")
	}
	if r[11] != "0" || r[12] != "0" {
		return "", fmt.Errorf("x87 entry state")
	}
	if (r[14] != "" && r[14] != "forward") || (r[15] != "yes" && r[15] != "no") {
		return "", fmt.Errorf("unknown entry contract")
	}
	for bound := range strings.SplitSeq(r[17], ",") {
		switch bound {
		case "", "DivideError", "FrameError", "TargetError":
		default:
			return "", fmt.Errorf("unsupported error bound")
		}
	}
	var args, returns, stores []string
	var in, out uint32
	seen := map[string]bool{}
	if r[6] != "" {
		for field := range strings.SplitSeq(r[6], ",") {
			p := strings.Split(field, ":")
			if len(p) != 3 || p[2] != "u32" || seen[p[1]] {
				return "", fmt.Errorf("unsupported argument type")
			}
			loc := p[1]
			seen[loc] = true
			if i, ok := laneIndex(loc); ok {
				in |= 1 << i
				args = append(args, fmt.Sprintf("input_lane(&input,%d)", i))
			} else if register.MatchString(loc) || loc == "esp" || loc == "fs_base" || loc == "eflags" {
				args = append(args, "input."+loc)
			} else {
				return "", fmt.Errorf("unsupported argument location")
			}
		}
	}
	if r[4] == "none" {
		if r[18] != "" || r[16] != "no" || r[17] != "" {
			return "", fmt.Errorf("unsupported context-free result")
		}
	} else {
		if r[16] != "yes" || r[18] != strconv.Itoa(len(args)) {
			return "", fmt.Errorf("unsupported context position")
		}
		switch r[4] {
		case "memory", "wide_memory", "host", "host_wide_memory", "word_host", "word_host_wide_memory":
			args = append(args, "&mut *h")
		case "read_closure":
			args = append(args, "|p,w| oxidised::Memory::read(&mut *h,p,w)")
		default:
			return "", fmt.Errorf("unsupported machine context")
		}
	}
	seen = map[string]bool{}
	for field := range strings.SplitSeq(r[8], ",") {
		loc, typ, _ := strings.Cut(field, ":")
		if typ != "u32" || seen[loc] || seen["esp"] {
			return "", fmt.Errorf("unsupported result type or order")
		}
		seen[loc] = true
		if i, ok := laneIndex(loc); ok {
			out |= 1 << i
			returns = append(returns, loc)
			stores = append(stores, fmt.Sprintf("output_lane(h.cpu,%d,%s);", i, loc))
		} else if register.MatchString(loc) || loc == "esp" {
			returns = append(returns, loc)
			stores = append(stores, "h.cpu."+loc+" = "+loc+";")
		} else {
			return "", fmt.Errorf("unsupported result location")
		}
	}
	if fmt.Sprintf("%08x", in) != r[9] || fmt.Sprintf("%08x", out) != r[10] {
		return "", fmt.Errorf("entry lane mask mismatch")
	}
	if hostMask != 0 {
		switch r[4] {
		case "host", "host_wide_memory", "word_host", "word_host_wide_memory":
		default:
			return "", fmt.Errorf("invalid host lane contract")
		}
		if r[1] != "bridged" || r[15] != "yes" || out&hostMask != 0 {
			return "", fmt.Errorf("invalid host lane contract")
		}
	}
	call := "oxidised::" + r[3] + "(" + strings.Join(args, ",") + ")"
	if r[16] == "yes" {
		call += "?"
	}
	lhs := strings.Join(returns, ",")
	if len(returns) > 1 {
		lhs = "(" + lhs + ")"
	}
	if r[6] != "" || r[1] == "bridged" {
		call = "let input = *h.cpu; let " + lhs + " = " + call + ";"
	} else {
		call = "let " + lhs + " = " + call + ";"
	}
	if r[1] == "bridged" {
		// Nested calls share h.cpu. A host-owned lane already has its
		// final value, even on a path that skipped dispatch altogether.
		if hostMask == 0 {
			call += " h.cpu.xmm = input.xmm; "
		} else if restore := ^(hostMask | out); restore != 0 {
			call += fmt.Sprintf(" restore_input_lanes(h.cpu,&input,0x%08x); ", restore)
		}
		for _, reg := range []string{"ecx", "edx", "ebx", "esi", "edi", "ebp"} {
			if !seen[reg] {
				call += "h.cpu." + reg + " = input." + reg + "; "
			}
		}
	}
	return call + strings.Join(stores, " "), nil
}

// No installation claim can follow from a converter cleanup value alone.
func reportABI(out string, order []string, entries map[string][]string, retained map[string]string) error {
	var report strings.Builder
	report.WriteString("entry\tform\tabi_screen\n")
	for _, at := range order {
		form, reason := "absent", "missing export"
		if row := entries[at]; row != nil {
			form, reason = row[1], retained[at]
			if form == "skipped" {
				reason = "converter skipped"
			} else if reason == "" {
				reason = "pending discovery checks"
			}
		}
		fmt.Fprintf(&report, "%s\t%s\t%s\n", at, form, reason)
	}
	if err := os.Mkdir(out, 0700); err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(out, "abi-screen.tsv"), []byte(report.String()), 0600)
}
