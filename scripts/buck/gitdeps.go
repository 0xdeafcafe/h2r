package main

import (
	"fmt"
	"hash/fnv"
	"regexp"
	"strings"
)

// Reindeer before #118 names a git_fetch by URL alone. Newer versions
// continue the FNV-1a hash with the revision. Each Rust string ends in
// 0xff. Only migrate a recognised URL-only hash.
var gitFetch = regexp.MustCompile(`(?m)^git_fetch\(\n    name = "([^"]+)-([0-9a-f]{16})\.git",\n    repo = "([^"]+)",\n    rev = "([0-9a-f]+)",`)

func normalizeGitRules(text string) string {
	roots := map[string]bool{}
	for _, match := range gitFetch.FindAllStringSubmatch(text, -1) {
		name, hash, repo, rev := match[1], match[2], match[3], match[4]
		root := name + "-" + hash
		h := fnv.New64a()
		h.Write([]byte(strings.TrimSuffix(strings.ToLower(repo), ".git") + "\xff"))
		if fmt.Sprintf("%016x", h.Sum64()) == hash {
			h.Write([]byte(rev + "\xff"))
			current := fmt.Sprintf("%s-%016x", name, h.Sum64())
			text = strings.ReplaceAll(text, root, current)
			root = current
		}
		roots[root] = true
	}

	// Before #119 Reindeer sets CARGO_MANIFEST_DIR to the whole checkout.
	// For conventional lib targets the correct path is in crate_root, even
	// with the old generator. Leave custom targets and explicit paths alone.
	lines := strings.Split(text, "\n")
	var root, dir string
	for i, line := range lines {
		if line == ")" {
			root, dir = "", ""
		}
		if path, ok := strings.CutPrefix(line, `    crate_root = "`); ok {
			dir, ok = strings.CutSuffix(path, `/src/lib.rs",`)
			root, _, _ = strings.Cut(dir, "/")
			if !ok || !roots[root] {
				root, dir = "", ""
			}
		}
		if root != "" && line == `        "CARGO_MANIFEST_DIR": "`+root+`",` {
			lines[i] = `        "CARGO_MANIFEST_DIR": "` + dir + `",`
		}
	}
	return strings.Join(lines, "\n")
}
