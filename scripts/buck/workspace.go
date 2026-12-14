package main

import (
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

type metaTarget struct {
	Kind    []string `json:"kind"`
	Name    string   `json:"name"`
	SrcPath string   `json:"src_path"`
	Test    bool     `json:"test"`
}

func (t metaTarget) hasKind(kind string) bool {
	for _, k := range t.Kind {
		if k == kind {
			return true
		}
	}
	return false
}

type metaPackage struct {
	ID           string       `json:"id"`
	Name         string       `json:"name"`
	Version      string       `json:"version"`
	Source       *string      `json:"source"`
	Description  *string      `json:"description"`
	ManifestPath string       `json:"manifest_path"`
	Targets      []metaTarget `json:"targets"`
}

type depKind struct {
	Kind   *string `json:"kind"`
	Target *string `json:"target"`
}

type nodeDep struct {
	Name     string    `json:"name"`
	Pkg      string    `json:"pkg"`
	DepKinds []depKind `json:"dep_kinds"`
}

type metaNode struct {
	ID       string    `json:"id"`
	Deps     []nodeDep `json:"deps"`
	Features []string  `json:"features"`
}

type metadataDoc struct {
	Packages         []metaPackage `json:"packages"`
	WorkspaceMembers []string      `json:"workspace_members"`
	Resolve          struct {
		Nodes []metaNode `json:"nodes"`
	} `json:"resolve"`
}

func metadata(repo string, rulesWeb bool) metadataDoc {
	args := []string{"metadata", "--format-version", "1", "--locked"}
	if rulesWeb {
		args = append(args, "--features", "studio/rules-web")
	}
	cmd := exec.Command("cargo", args...)
	cmd.Dir = repo
	cmd.Stderr = os.Stderr
	out, err := cmd.Output()
	if err != nil {
		fatalf("cargo metadata: %v", err)
	}
	var doc metadataDoc
	if err := json.Unmarshal(out, &doc); err != nil {
		fatalf("cargo metadata: %v", err)
	}
	return doc
}

// Workspace is the resolved package graph.
type Workspace struct {
	repo           string
	packages       map[string]*metaPackage
	members        map[string]bool
	nodes          map[string]*metaNode
	dirs           map[string]string
	thirdPartyKeys map[string]string
}

func newWorkspace(repo string, meta metadataDoc) *Workspace {
	ws := &Workspace{
		repo:     repo,
		packages: map[string]*metaPackage{},
		members:  map[string]bool{},
		nodes:    map[string]*metaNode{},
		dirs:     map[string]string{},
	}
	for i := range meta.Packages {
		ws.packages[meta.Packages[i].ID] = &meta.Packages[i]
	}
	for _, m := range meta.WorkspaceMembers {
		ws.members[m] = true
	}
	for i := range meta.Resolve.Nodes {
		ws.nodes[meta.Resolve.Nodes[i].ID] = &meta.Resolve.Nodes[i]
	}
	for pid := range ws.members {
		rel, err := filepath.Rel(repo, filepath.Dir(ws.packages[pid].ManifestPath))
		if err != nil {
			fatalf("%v", err)
		}
		ws.dirs[pid] = filepath.ToSlash(rel)
	}
	ws.thirdPartyKeys = ws.computeThirdPartyKeys()
	return ws
}

// computeThirdPartyKeys is the dependency key in build/third-party/rust per
// external package id. A name used at two versions gets a version suffix on
// each.
func (ws *Workspace) computeThirdPartyKeys() map[string]string {
	used := map[string]map[string]bool{}
	for member := range ws.members {
		for _, dep := range ws.nodes[member].Deps {
			if !ws.members[dep.Pkg] {
				name := ws.packages[dep.Pkg].Name
				if used[name] == nil {
					used[name] = map[string]bool{}
				}
				used[name][dep.Pkg] = true
			}
		}
	}
	keys := map[string]string{}
	for name, ids := range used {
		for pid := range ids {
			if len(ids) == 1 {
				keys[pid] = name
			} else {
				parts := strings.Split(ws.packages[pid].Version, ".")
				keys[pid] = fmt.Sprintf("%s-%s_%s", name, parts[0], parts[1])
			}
		}
	}
	return keys
}

func (ws *Workspace) libTarget(pid string) *metaTarget {
	pkg := ws.packages[pid]
	for i := range pkg.Targets {
		for _, k := range []string{"lib", "rlib", "proc-macro", "cdylib", "staticlib", "dylib"} {
			if pkg.Targets[i].hasKind(k) {
				return &pkg.Targets[i]
			}
		}
	}
	return nil
}

func (ws *Workspace) label(pid string) string {
	if ws.members[pid] {
		return fmt.Sprintf("//%s:%s", ws.dirs[pid], ws.packages[pid].Name)
	}
	return "//build/third-party/rust:" + ws.thirdPartyKeys[pid]
}

func (ws *Workspace) sortedMembers() []string {
	pids := make([]string, 0, len(ws.members))
	for pid := range ws.members {
		pids = append(pids, pid)
	}
	sort.Slice(pids, func(i, j int) bool { return ws.dirs[pids[i]] < ws.dirs[pids[j]] })
	return pids
}
