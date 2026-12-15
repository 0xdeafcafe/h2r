// Audit repeated Studio floor sectors without exporting geometry.
package main

import (
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"os"
	"sort"
	"strings"
)

type point [3]float64
type digest = [32]byte
type set map[digest]bool
type key struct {
	Map string `json:"map"`
	BSP int    `json:"bsp"`
}
type pair struct {
	A      key `json:"a"`
	B      key `json:"b"`
	Shared int `json:"shared"`
}
type recommendation struct {
	key
	Unique   int  `json:"unique"`
	Repeated int  `json:"repeated_in_kept"`
	Omit     bool `json:"suggest_omit"`
}
type report struct {
	Game  string           `json:"game"`
	Pairs []pair           `json:"pairs"`
	Plan  []recommendation `json:"plan"`
	Folds [][]string       `json:"fold_groups"`
}

func fingerprint(ring []point) digest {
	for i, p := range ring {
		for j, v := range p {
			if v == 0 {
				ring[i][j] = 0
			}
		}
	}
	sort.Slice(ring, func(i, j int) bool {
		for k := 0; k < 3; k++ {
			if ring[i][k] != ring[j][k] {
				return ring[i][k] < ring[j][k]
			}
		}
		return false
	})
	// Finite numbers only, as decoded from JSON.
	b, _ := json.Marshal(ring)
	return sha256.Sum256(b)
}
func read(in io.Reader, game string) (map[key]set, error) {
	if game != "" && game != "halo2" {
		return nil, fmt.Errorf("only -game halo2 is supported")
	}
	sets := map[key]set{}
	d := json.NewDecoder(in)
	for {
		var r struct {
			Game, Map string
			BSP       *int
			Floor     *bool
			Ring      [][]float64
		}
		err := d.Decode(&r)
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, err
		}
		if r.Game == "" {
			r.Game = game
		}
		if r.Game != "halo2" {
			return nil, fmt.Errorf("expected halo2, pass -game halo2 for untagged captures")
		}
		if strings.TrimSpace(r.Map) == "" || r.BSP == nil || *r.BSP < 0 || r.Floor == nil {
			return nil, fmt.Errorf("missing map, bsp or floor")
		}
		if !*r.Floor {
			continue
		}
		if len(r.Ring) < 3 {
			return nil, fmt.Errorf("short floor ring")
		}
		ring := make([]point, len(r.Ring))
		for i, v := range r.Ring {
			if len(v) != 3 {
				return nil, fmt.Errorf("expected xyz vertex")
			}
			copy(ring[i][:], v)
		}
		k := key{r.Map, *r.BSP}
		if sets[k] == nil {
			sets[k] = set{}
		}
		sets[k][fingerprint(ring)] = true
	}
	if len(sets) == 0 {
		return nil, fmt.Errorf("no floor sectors")
	}
	return sets, nil
}
func intersection(a, b set) int {
	if len(a) > len(b) {
		a, b = b, a
	}
	count := 0
	for h := range a {
		if b[h] {
			count++
		}
	}
	return count
}
func audit(sets map[key]set) report {
	r := report{Game: "halo2", Pairs: []pair{}}
	var keys []key
	family := map[string]string{}
	for k := range sets {
		keys = append(keys, k)
		family[k.Map] = k.Map
	}
	sort.Slice(keys, func(i, j int) bool {
		a, b := keys[i], keys[j]
		if len(sets[a]) != len(sets[b]) {
			return len(sets[a]) > len(sets[b])
		}
		return a.Map < b.Map || a.Map == b.Map && a.BSP < b.BSP
	})
	kept := set{}
	for i, k := range keys {
		n := intersection(sets[k], kept)
		omit := n*5 >= 4*len(sets[k])
		r.Plan = append(r.Plan, recommendation{k, len(sets[k]), n, omit})
		if !omit {
			for h := range sets[k] {
				kept[h] = true
			}
		}
		for _, l := range keys[:i] {
			shared := intersection(sets[k], sets[l])
			if shared == 0 {
				continue
			}
			r.Pairs = append(r.Pairs, pair{l, k, shared})
			from, to := family[k.Map], family[l.Map]
			if from != to {
				for name, id := range family {
					if id == from {
						family[name] = to
					}
				}
			}
		}
	}
	groups := map[string][]string{}
	for name, id := range family {
		groups[id] = append(groups[id], name)
	}
	for _, g := range groups {
		sort.Strings(g)
		r.Folds = append(r.Folds, g)
	}
	sort.Slice(r.Folds, func(i, j int) bool { return r.Folds[i][0] < r.Folds[j][0] })
	return r
}
func main() {
	game := flag.String("game", "", "source game for untagged Studio records (halo2)")
	flag.Parse()
	if flag.NArg() != 0 {
		flag.Usage()
		os.Exit(2)
	}
	sets, err := read(os.Stdin, *game)
	if err == nil {
		err = json.NewEncoder(os.Stdout).Encode(audit(sets))
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
