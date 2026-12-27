package main

import (
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestCleanIntake(t *testing.T) {
	const body = "pub fn double(value: u32) -> u32 { value.wrapping_mul(2) }\n"
	for _, tc := range []struct{ kind, decision string }{
		{"secondary", "secondary-entry"},
		{"pointer", "review-pointer-result"},
		{"taken", "review-callers"}, {"legacy", "review-callers"},
		{"unsigned", "review-scalar-result"}, {"manifest-result", "review-scalar-result"},
		{"source-result", "review-scalar-result"}, {"scalar", "candidate"},
		{"missing", ""}, {"badFlag", ""}, {"legacyExtra", ""},
		{"good", "candidate"}, {"partial", "partial-paths"}, {"existing", "review-existing"}, {"unknown", "unplaced"}, {"collision", "destination-conflict"},
		{"tamper", ""}, {"order", ""}, {"escape", ""}, {"failed", ""}, {"empty", ""}, {"crlf", ""}, {"target", ""}, {"duplicate", ""}, {"digestLF", ""},
	} {
		t.Run(tc.kind, func(t *testing.T) {
			dir := t.TempDir()
			write := func(name, data string) {
				t.Helper()
				if err := os.WriteFile(filepath.Join(dir, name), []byte(data), 0600); err != nil {
					t.Fatal(err)
				}
			}
			write("one.rs", body)
			write("two.rs", body)
			row := "00012000\tdouble\tfn double(value: u32) -> u32\tone.rs\t4/4\t2/2\t0\n"
			manifest := cleanHeader + "\n" + row
			hashes := fmt.Sprintf("00012000\t%x\n", sha256.Sum256([]byte(body)))
			place := cleanPlace{Crate: "sim-ai", Folder: "actor"}
			allowed := map[string]bool{"00012000": true, "00012001": true}
			switch tc.kind {
			case "secondary":
				place.Container = "00012001"
			case "scalar":
				place.ScalarResult = "u32"
			case "unsigned":
				place.ScalarResult = "i16"
			case "manifest-result":
				place.ScalarResult = "u32"
				manifest = strings.Replace(manifest, "-> u32", "-> i32", 1)
			case "source-result":
				place.ScalarResult = "i32"
				manifest = strings.Replace(manifest, "-> u32", "-> i32", 1)
			case "taken":
				manifest = strings.Replace(manifest, "\t0\n", "\t1\n", 1)
			case "legacy":
				manifest = legacyCleanHeader + "\n" + strings.Replace(row, "\t0\n", "\n", 1)
			case "legacyExtra":
				manifest = legacyCleanHeader + "\n" + row
			case "missing":
				manifest = strings.Replace(manifest, "\t0\n", "\n", 1)
			case "badFlag":
				manifest = strings.Replace(manifest, "\t0\n", "\t01\n", 1)
			case "pointer":
				place.PointerResult = true
			case "partial":
				manifest = strings.Replace(manifest, "2/2", "1/2", 1)
			case "existing":
				place.Existing = "sim_ai::actor::double"
			case "unknown":
				place = cleanPlace{}
			case "tamper":
				write("one.rs", body+"\n")
			case "escape":
				manifest = strings.Replace(manifest, "one.rs", "../one.rs", 1)
			case "failed":
				manifest = strings.Replace(manifest, "4/4", "3/4", 1)
			case "empty":
				manifest = strings.Replace(manifest, "4/4", "0/0", 1)
			case "crlf":
				manifest = strings.ReplaceAll(manifest, "\n", "\r\n")
			case "target":
				delete(allowed, "00012000")
			case "duplicate":
				manifest += row
			case "collision", "order":
				second := strings.NewReplacer("00012000", "00012001", "one.rs", "two.rs").Replace(row)
				manifest += second
				hashes += strings.Replace(hashes, "00012000", "00012001", 1)
				if tc.kind == "order" {
					manifest = cleanHeader + "\n" + second + row
				}
			}
			write("README.tsv", manifest)
			digest := fmt.Sprintf("%x\n", sha256.Sum256([]byte(hashes)))
			if tc.kind == "digestLF" {
				digest = strings.TrimSpace(digest)
			}
			write("DIGEST", digest)
			out := filepath.Join(t.TempDir(), "out")
			err := stageClean(dir, out, allowed, map[string]cleanPlace{"00012000": place, "00012001": place})
			if tc.decision == "" {
				if err == nil {
					t.Fatal("accepted invalid export")
				}
				if _, err := os.Stat(out); !os.IsNotExist(err) {
					t.Fatal("partial output")
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			report, err := os.ReadFile(filepath.Join(out, "intake.tsv"))
			if err != nil {
				t.Fatal(err)
			}
			for _, line := range strings.Split(strings.TrimSuffix(string(report), "\n"), "\n")[1:] {
				if !strings.HasSuffix(line, "\t"+tc.decision) {
					t.Fatalf("wrong decision %s", line)
				}
			}
			got, err := os.ReadFile(filepath.Join(out, "sim-ai/src/actor/double.rs"))
			if tc.decision == "candidate" {
				if err != nil || string(got) != body {
					t.Fatalf("source mismatch %v", err)
				}
			} else if !os.IsNotExist(err) {
				t.Fatal("held source staged")
			}
		})
	}
}
