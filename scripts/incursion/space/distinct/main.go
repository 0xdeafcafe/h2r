// Merge Studio scalar surveys. Each retained measurement keeps its original
// distances. Quantization affects only the equivalence test.
package main

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"sort"
	"strings"
	"unicode/utf8"
)

type identity struct{ Level, BSP, ID string }
type fingerprint [3]int
type record struct {
	identity
	key  fingerprint
	data []byte
	rank [32]byte
}
type stats struct {
	Input   int            `json:"input"`
	SameID  int            `json:"same_sample"`
	Within  int            `json:"within_map_duplicates"`
	Across  int            `json:"across_map_duplicates"`
	Renamed int            `json:"disambiguated_ids"`
	Global  bool           `json:"global"`
	Kept    int            `json:"kept"`
	Maps    map[string]int `json:"kept_by_map"`
}

func ray(raw json.RawMessage) (float64, error) {
	var d *float64
	if err := json.Unmarshal(raw, &d); err != nil || d != nil && *d < 0 {
		return 0, fmt.Errorf("expected a nonnegative distance or null")
	}
	if d == nil {
		return math.Inf(1), nil
	}
	return *d, nil
}

// Descriptive metadata only. Never feed these labels into a cover predictor.
func areaLabel(left, right, ceiling float64) string {
	sides := 0
	for _, d := range []float64{left, right} {
		if d <= 4 {
			sides++
		}
	}
	if ceiling <= 16 {
		return [...]string{"overhead_open_sides", "one_sided_overhang", "overhead_confined"}[sides]
	}
	return [...]string{"exposed", "exposed_one_side", "exposed_confined"}[sides]
}

// Use exact field names and refuse duplicate keys so different JSON decoders
// cannot silently disagree on the sample identity or its measurements.
func parse(line []byte) (record, error) {
	var r record
	if !utf8.Valid(line) {
		return r, fmt.Errorf("invalid UTF-8")
	}
	var raw map[string]json.RawMessage
	if err := json.Unmarshal(line, &raw); err != nil {
		return r, err
	}
	dec := json.NewDecoder(bytes.NewReader(line))
	if tok, _ := dec.Token(); tok != json.Delim('{') {
		return r, fmt.Errorf("expected object")
	}
	n := 0
	for dec.More() {
		_, _ = dec.Token()
		var b json.RawMessage
		if err := dec.Decode(&b); err != nil {
			return r, err
		}
		n++
	}
	if n != len(raw) {
		return r, fmt.Errorf("repeated JSON key")
	}
	var faction string
	for _, k := range []string{"map", "id", "faction"} {
		var s string
		if json.Unmarshal(raw[k], &s) != nil || strings.TrimSpace(s) == "" || strings.TrimSpace(s) != s {
			return r, fmt.Errorf("invalid %s", k)
		}
		switch k {
		case "map":
			r.Level = strings.ToLower(s)
		case "id":
			r.ID = s
		case "faction":
			faction = strings.ToLower(s)
		}
	}
	switch faction {
	case "forerunner", "human", "covenant":
	default:
		return r, fmt.Errorf("unsupported faction %q", faction)
	}
	if b, ok := raw["bsp"]; ok {
		var i int
		if json.Unmarshal(b, &i) != nil || i < 0 || string(b) == "null" {
			return r, fmt.Errorf("invalid bsp")
		}
		r.BSP = fmt.Sprint(i)
	}
	var rays [3]float64
	for i, k := range []string{"left", "right", "ceiling"} {
		v, err := ray(raw[k])
		if err != nil {
			return r, fmt.Errorf("%s: %w", k, err)
		}
		rays[i] = v
		r.key[i] = int(math.Floor(math.Min(v, 16)*4 + .5))
	}
	if rays[2] > 16 {
		r.key[2] = 65
	}
	if r.key[0] > r.key[1] {
		r.key[0], r.key[1] = r.key[1], r.key[0]
	}
	// Preserve extra metadata as well as the measured fields.
	raw["area_label"], _ = json.Marshal(areaLabel(rays[0], rays[1], rays[2]))
	r.data, _ = json.Marshal(raw)
	// Ordering depends on the map and quantized rays, never a renamed ID.
	r.rank = sha256.Sum256([]byte(fmt.Sprintf("%s/%v", r.Level, r.key)))
	return r, nil
}

func load(path string, rows *[]record) error {
	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	start := len(*rows)
	s := bufio.NewScanner(f)
	for i := 1; s.Scan(); i++ {
		if len(bytes.TrimSpace(s.Bytes())) == 0 {
			continue
		}
		r, err := parse(s.Bytes())
		if err != nil {
			return fmt.Errorf("%s:%d: %w", path, i, err)
		}
		*rows = append(*rows, r)
	}
	if err := s.Err(); err != nil {
		return fmt.Errorf("%s: %w", path, err)
	}
	if len(*rows) == start {
		return fmt.Errorf("%s: no records", path)
	}
	return nil
}

func merge(paths []string, global bool, out, summary io.Writer) error {
	if len(paths) == 0 {
		return fmt.Errorf("usage: distinct [-global] FILE.jsonl [FILE.jsonl ...]")
	}
	var rows []record
	for _, path := range paths {
		if err := load(path, &rows); err != nil {
			return err
		}
	}
	report := stats{Input: len(rows), Global: global, Maps: map[string]int{}}
	// Deterministic order independent of file and line order. Hash ordering
	// avoids choosing representatives by distance or surface number.
	sort.Slice(rows, func(i, j int) bool {
		if rows[i].rank == rows[j].rank {
			return bytes.Compare(rows[i].data, rows[j].data) < 0
		}
		return bytes.Compare(rows[i].rank[:], rows[j].rank[:]) < 0
	})
	ids := map[identity]fingerprint{}
	type localKey struct {
		level string
		key   fingerprint
	}
	local := map[localKey]bool{}
	queues := map[string][]record{}
	var levels []string
	for _, r := range rows {
		if old, ok := ids[r.identity]; ok {
			if old != r.key {
				return fmt.Errorf("conflicting readings for %+v", r.identity)
			}
			report.SameID++
			continue
		}
		ids[r.identity] = r.key
		k := localKey{r.Level, r.key}
		if local[k] {
			report.Within++
			continue
		}
		local[k] = true
		if _, ok := queues[r.Level]; !ok {
			levels = append(levels, r.Level)
			report.Maps[r.Level] = 0
		}
		queues[r.Level] = append(queues[r.Level], r)
	}
	sort.Strings(levels)
	// Each map gets one successful selection per round, skipping collisions
	// without losing its turn. Rotate the first map on each successive round.
	seen := map[fingerprint]bool{}
	used := map[[2]string]bool{}
	for round := 0; ; round++ {
		before := report.Kept
		for i := range levels {
			m := levels[(i+round)%len(levels)]
			for len(queues[m]) > 0 {
				r := queues[m][0]
				queues[m] = queues[m][1:]
				if global && seen[r.key] {
					report.Across++
					continue
				}
				seen[r.key] = true
				// A surface index can recur in a different BSP. Keep both readings
				// when distinct and qualify only a colliding training identifier.
				id := r.ID
				if used[[2]string{m, id}] {
					for suffix := 1; used[[2]string{m, id}]; suffix++ {
						id = fmt.Sprintf("%s@bsp%s-%d", r.ID, r.BSP, suffix)
					}
					var fields map[string]json.RawMessage
					if err := json.Unmarshal(r.data, &fields); err != nil {
						return err
					}
					fields["id"], _ = json.Marshal(id)
					r.data, _ = json.Marshal(fields)
					report.Renamed++
				}
				used[[2]string{m, id}] = true
				if _, err := fmt.Fprintf(out, "%s\n", r.data); err != nil {
					return err
				}
				report.Kept++
				report.Maps[m]++
				break
			}
		}
		if before == report.Kept {
			break
		}
	}
	return json.NewEncoder(summary).Encode(report)
}
func main() {
	global := flag.Bool("global", false, "also deduplicate fingerprints across maps by round robin")
	flag.Parse()
	if err := merge(flag.Args(), *global, os.Stdout, os.Stderr); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
