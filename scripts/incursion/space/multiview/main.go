// Studio Agent API only. No raw meshes or positions are saved.
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"hash/fnv"
	"math"
	"net"
	"os"
	"sort"
	"time"
)

type P [3]float64
type S struct {
	Index         int
	Bsp, Surface  int
	Instance      *int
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

var base, angles *json.Encoder

type capture struct {
	rankID  string
	covered bool
	point   P
	a, b    float64
	data    J
}

func ray(p, d P) (*float64, *S) {
	var r struct {
		Distance *float64
		Surface  *S
	}
	call("collision.at", J{"origin": p, "dir": d}, &r)
	return r.Distance, r.Surface
}
func sq(v float64) float64 { return v * v }

type options struct {
	level, faction, mode string
}

var known = map[string][2]string{
	"ascension": {"original", "forerunner"}, "lockout": {"original", "forerunner"}, "waterworks": {"original", "forerunner"},
	"headlong": {"original", "human"}, "zanzibar": {"original", "human"}, "midship": {"original", "covenant"},
	"beavercreek": {"mp", "forerunner"}, "burial_mounds": {"mp", "forerunner"}, "coagulation": {"mp", "forerunner"},
	"colossus": {"mp", "covenant"}, "cyclotron": {"mp", "human"}, "foundation": {"mp", "human"},
	"05a_deltaapproach": {"campaign", "forerunner"}, "05b_deltatowers": {"campaign", "forerunner"},
	"03a_oldmombasa": {"campaign", "human"}, "07a_highcharity": {"campaign", "covenant"},
}

func (s S) key(m string) string {
	placement := "structure"
	if s.Instance != nil {
		placement = fmt.Sprintf("instance%d", *s.Instance)
	}
	return fmt.Sprintf("%s-%d-%s-%d", m, s.Bsp, placement, s.Surface)
}
func sameGround(s S, g *S) bool {
	return g != nil && g.Index == s.Index && g.key("") == s.key("")
}
func rank(s string) uint64 { h := fnv.New64a(); h.Write([]byte(s)); return h.Sum64() }
func selectAngles(samples []capture, campaign bool) []capture {
	if campaign {
		sort.SliceStable(samples, func(i, j int) bool { return samples[i].data["ceiling"] != nil && samples[j].data["ceiling"] == nil })
		if len(samples) > 24 {
			return samples[:24]
		}
		return samples
	}
	var strata [2][]capture
	for _, c := range samples {
		n := 0
		if c.covered {
			n = 1
		}
		strata[n] = append(strata[n], c)
	}
	for _, g := range strata {
		sort.SliceStable(g, func(i, j int) bool { return rank(g[i].rankID) < rank(g[j].rankID) })
	}
	var out []capture
	for i := 0; i < len(samples) && len(out) < 24; i++ {
		for _, g := range strata {
			if i < len(g) && len(out) < 24 {
				out = append(out, g[i])
			}
		}
	}
	return out
}
func (o options) sample(bsp int) int {
	m := o.level
	campaign := o.mode == "campaign"
	limit := 192
	if campaign {
		limit = 80
	} else if o.mode == "original" {
		limit = 128
	}
	t := time.Now()
	var picked []S
	var chosen []P
	var samples []capture
	var total int
	for page := 0; !campaign || page < 12; page++ {
		var q struct {
			Matching int
			Errors   []any
			Surfaces []S
		}
		off := page * 200
		if campaign {
			off = (total / 12) * ((page * 5) % 12)
		}
		params := J{"class": "drawn", "limit": 200, "offset": off}
		if campaign {
			params["bsp"] = bsp
		}
		call("collision.surfaces", params, &q)
		if len(q.Errors) > 0 {
			panic("bad collision")
		}
		total = q.Matching
		for _, s := range q.Surfaces {
			if campaign && s.Bsp != bsp {
				panic("bsp mismatch")
			}
			if s.Plane[2] >= math.Cos(math.Pi/6) && s.Area >= .5 && s.Covered >= .5 && len(s.Ring) > 2 {
				picked = append(picked, s)
			}
		}
		if campaign && (len(picked) > 300 || total <= 200) || !campaign && off+200 >= total {
			break
		}
	}
	sort.SliceStable(picked, func(i, j int) bool { return picked[i].Area > picked[j].Area })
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
		h, ground := ray(p, P{0, 0, -1})
		if h == nil || math.Abs(*h-.6) > .025 || !sameGround(s, ground) {
			continue
		}
		p[2] -= .55
		up, _ := ray(p, P{0, 0, 1})
		if up != nil {
			*up += .05
			if *up < 1 {
				continue
			}
		}
		p[2] += .55
		left, _ := ray(p, P{a, b, 0})
		right, _ := ray(p, P{-a, -b, 0})
		if (left != nil && *left < .25) || (right != nil && *right < .25) {
			continue
		}
		chosen = append(chosen, s.Center)
		var ceiling any
		if up != nil {
			ceiling = *up
		}
		row := J{"map": m, "faction": o.faction, "id": s.key(m), "instance": s.Instance, "surface": s.Surface, "bsp": s.Bsp, "left": left, "right": right, "ceiling": ceiling}
		check(base.Encode(row))
		rankID := fmt.Sprintf("%s-%d-%d-%d", m, s.Bsp, s.Surface, s.Index)
		if o.mode == "original" {
			rankID = fmt.Sprintf("%s-%d", m, s.Index)
		}
		samples = append(samples, capture{rankID, up != nil && *up <= 16, p, a, b, row})
		if len(chosen) == limit {
			break
		}
	}
	fmt.Fprintf(os.Stderr, "%s bsp=%d available=%d candidates=%d kept=%d time=%v\n", m, bsp, total, len(picked), len(chosen), time.Since(t))
	if angles != nil {
		for _, c := range selectAngles(samples, campaign) {
			for k := 0; k < 8; k++ {
				if k > 0 {
					sn, cs := math.Sincos(float64(k) * math.Pi / 8)
					x, y := c.a*cs-c.b*sn, c.a*sn+c.b*cs
					c.data["left"], _ = ray(c.point, P{x, y, 0})
					c.data["right"], _ = ray(c.point, P{-x, -y, 0})
				}
				c.data["angle"] = k
				check(angles.Encode(c.data))
			}
		}
	}
	return len(chosen)
}

func (o options) collect(onlyBSP int) {
	var status struct{ Docs []struct{ Open, Dirty bool } }
	call("session.status", J{}, &status)
	for _, d := range status.Docs {
		if d.Open || d.Dirty {
			panic("use a clean private Studio session with a source and no documents")
		}
	}
	call("doc.open", J{"map": o.level}, nil)
	defer call("doc.close", J{"doc": "map"}, nil)
	if o.mode != "campaign" {
		o.sample(-1)
		return
	}
	var q struct {
		Bsps   []string
		Errors []any
	}
	call("collision.surfaces", J{"limit": 1, "class": "drawn"}, &q)
	if len(q.Errors) > 0 || len(q.Bsps) == 0 {
		panic("no usable bsp list")
	}
	seen := 0
	for b := range q.Bsps {
		if onlyBSP >= 0 && b != onlyBSP {
			continue
		}
		if o.sample(b) >= 50 {
			seen++
		}
		if seen == 2 {
			break
		}
	}
}
func fresh(path string) *os.File {
	f, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0644)
	check(err)
	return f
}
func main() {
	var o options
	onlyBSP := flag.Int("bsp", -1, "campaign BSP index, default scans in order")
	var socket, out, anglePath string
	flag.StringVar(&socket, "socket", "", "private Studio socket with the source already open")
	flag.StringVar(&o.level, "map", "", "one Studio map name")
	flag.StringVar(&o.mode, "mode", "", "original, mp or campaign (defaults from map)")
	flag.StringVar(&o.faction, "faction", "", "forerunner, covenant or human (defaults from map)")
	flag.StringVar(&out, "out", "", "fresh primary JSONL path")
	flag.StringVar(&anglePath, "angles", "", "optional fresh eight-angle JSONL path")
	flag.Parse()
	if o.mode == "" {
		o.mode = known[o.level][0]
	}
	if o.faction == "" {
		o.faction = known[o.level][1]
	}
	if *onlyBSP < -1 || (*onlyBSP >= 0 && o.mode != "campaign") || flag.NArg() != 0 || socket == "" || o.level == "" || out == "" || out == anglePath ||
		(o.mode != "mp" && o.mode != "campaign" && o.mode != "original") ||
		(o.faction != "forerunner" && o.faction != "covenant" && o.faction != "human") {
		flag.Usage()
		os.Exit(2)
	}
	var primary, extra bytes.Buffer
	base = json.NewEncoder(&primary)
	if anglePath != "" {
		angles = json.NewEncoder(&extra)
	}
	for _, p := range []string{out, anglePath} {
		if p != "" {
			if _, e := os.Lstat(p); !os.IsNotExist(e) {
				panic("require a fresh output path: " + p)
			}
		}
	}
	c, e := net.Dial("unix", socket)
	check(e)
	defer c.Close()
	enc = json.NewEncoder(c)
	dec = json.NewDecoder(c)
	o.collect(*onlyBSP)
	if primary.Len() == 0 {
		panic("no qualifying surfaces")
	}
	f := fresh(out)
	if anglePath != "" {
		a := fresh(anglePath)
		_, e = extra.WriteTo(a)
		check(e)
		check(a.Close())
	}
	_, e = primary.WriteTo(f)
	check(e)
	check(f.Close())
}
