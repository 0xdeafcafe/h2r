// Studio Agent API only. No raw meshes or positions are saved.
package main

import (
	"encoding/json"
	"fmt"
	"math"
	"net"
	"os"
	"sort"
	"time"
)

type P [3]float64
type S struct {
	Index         int
	Center        P
	Plane         [4]float64
	Area, Covered float64
	Ring          []P
}
type J = map[string]any

var enc *json.Encoder
var dec *json.Decoder
var id int

func check(e error) {
	if e != nil {
		panic(e)
	}
}
func call(m string, p J, r any) {
	id++
	check(enc.Encode(J{"jsonrpc": "2.0", "id": id, "method": m, "params": p}))
	var x struct {
		ID     int
		Result json.RawMessage
		Error  *struct{ Message string }
	}
	check(dec.Decode(&x))
	if x.Error != nil {
		panic(m + ": " + x.Error.Message)
	}
	if x.ID != id {
		panic("ID")
	}
	if r != nil {
		check(json.Unmarshal(x.Result, r))
	}
}
func ray(p, d P) *float64 {
	var r struct{ Distance *float64 }
	call("collision.at", J{"origin": p, "dir": d}, &r)
	return r.Distance
}
func sq(v float64) float64 { return v * v }
func sample(m, f string) {
	t := time.Now()
	call("doc.open", J{"map": m}, nil)
	var picked []S
	for off := 0; ; off += 200 {
		var q struct {
			Matching int
			Errors   []any
			Surfaces []S
		}
		call("collision.surfaces", J{"class": "drawn", "limit": 200, "offset": off}, &q)
		if len(q.Errors) > 0 {
			panic("invalid collision")
		}
		for _, s := range q.Surfaces {
			if s.Plane[2] >= math.Cos(math.Pi/6) && s.Area >= 0.5 && s.Covered >= 0.5 && len(s.Ring) > 2 {
				picked = append(picked, s)
			}
		}
		if off+200 >= q.Matching {
			break
		}
	}
	sort.SliceStable(picked, func(i, j int) bool { return picked[i].Area > picked[j].Area })
	var chosen []P
	for _, s := range picked {
		p := s.Center
		near := false
		for _, c := range chosen {
			if sq(c[0]-p[0])+sq(c[1]-p[1])+sq(c[2]-p[2]) < 1.5*1.5 {
				near = true
				break
			}
		}
		if near {
			continue
		}
		var a, b, best float64
		for j, u := range s.Ring {
			v := s.Ring[(j+1)%len(s.Ring)]
			x, y := v[0]-u[0], v[1]-u[1]
			l := math.Hypot(x, y)
			if l > best {
				a, b, best = -y/l, x/l, l
			}
		}
		if best == 0 {
			continue
		}
		p[2] += .6
		h := ray(p, P{0, 0, -1})
		if h == nil || math.Abs(*h-.6) > .025 {
			continue
		}
		p[2] -= .55
		up := ray(p, P{0, 0, 1})
		if up != nil {
			*up += .05
			if *up < 1 {
				continue
			}
		}
		p[2] += .55
		left, right := ray(p, P{a, b, 0}), ray(p, P{-a, -b, 0})
		if (left != nil && *left < .25) || (right != nil && *right < .25) {
			continue
		}
		chosen = append(chosen, s.Center)
		check(json.NewEncoder(os.Stdout).Encode(J{"map": m, "faction": f, "ceiling": up, "left": left, "right": right, "id": fmt.Sprintf("%s-%d", m, s.Index)}))
		if len(chosen) == 128 {
			break
		}
	}
	fmt.Fprintf(os.Stderr, "%s %d candidates %d measurements %s\n", m, len(picked), len(chosen), time.Since(t))
}
func main() {
	c, e := net.Dial("unix", os.Args[1])
	check(e)
	defer c.Close()
	enc = json.NewEncoder(c)
	dec = json.NewDecoder(c)
	for _, m := range os.Args[2:] {
		f := map[string]string{"ascension": "forerunner", "midship": "covenant", "headlong": "human", "lockout": "forerunner", "waterworks": "forerunner", "zanzibar": "human"}[m]
		if f == "" {
			panic(m)
		}
		sample(m, f)
	}
	call("doc.close", J{"doc": "map"}, nil)
}
