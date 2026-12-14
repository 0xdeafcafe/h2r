package main

import (
	"errors"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"strings"
)

const h3MpCheckDoc = `Check spawns and movement with a dedicated, settings-enabled h2 serve.

h3-mp-check [flags] SOCKET [halo3:halo3_guardian ...]

Use --campaign with explicit cases for a campaign spawn. Otherwise each case loads Slayer. Use a disposable settings directory.
The default covers all three sandboxes on 11 Halo 3 and two older maps.
`

// mpbCaller is the check's `call`: `h2 agent` with the deadline the original
// computed. A call may carry the reserved param "rpc_timeout" (seconds) to
// set the whole deadline, as the Python rpc_timeout keyword did; it is not
// sent to the game. In a campaign, session.wait waits at least 400 s: a
// cold debug run can spend most of the normal deadline loading the joined
// BSP, and the tick targets stay the same at slower frame rates.
func mpbCaller(h2, socket string, campaign bool) Call {
	return agentCaller(h2, socket, 230, func(method string, params Obj) Obj {
		if campaign && method == "session.wait" {
			p := Obj{}
			for k, v := range params {
				p[k] = v
			}
			ms := 0.0
			if v, ok := p["timeout_ms"]; ok {
				ms = num(v)
			}
			p["timeout_ms"] = math.Max(400_000, ms)
			return p
		}
		return params
	})
}

type mpbArgs struct {
	h2, captures                                               string
	gate, ledges, jump, firstPerson, campaign                  bool
	sierraDam                                                  string
	pathB, substation, gruntCamp, sierraRoute, sierraRevert    bool
	workertownRoute, crowsNestRoute, tsavoRoute, covenantRoute bool
	arkBowl, floodgateExit, warehouseRoute, launchers          bool
	socket                                                     string
	cases                                                      []string
}

type mpbUsageError struct{ msg string }

func (e *mpbUsageError) Error() string { return e.msg }

func mpbParse(argv []string, out io.Writer) (*mpbArgs, error) {
	a := &mpbArgs{}
	fs := flag.NewFlagSet("h3-mp-check", flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	fs.StringVar(&a.h2, "h2", "h2", "")
	fs.StringVar(&a.captures, "captures", "", "save spawn frames and camera data here")
	fs.BoolVar(&a.gate, "gate", false, "operate Last Resort's gate and check both machines")
	fs.BoolVar(&a.ledges, "ledges", false, "compare walking and jumping onto two Last Resort ledges")
	fs.BoolVar(&a.jump, "jump", false, "measure standing jump height and landing at spawn")
	fs.BoolVar(&a.firstPerson, "first-person", false, "check Halo 1 or Halo 3 spawn draws and transform scales")
	fs.BoolVar(&a.campaign, "campaign", false, "check campaign mode instead of Slayer")
	fs.StringVar(&a.sierraDam, "sierra-dam", "", "probe automatic changes from the crater to the dam over retained ground {main,alternate}")
	fs.BoolVar(&a.pathB, "path-b", false, "include the Path B Jackal pools and objectives after Substation")
	fs.BoolVar(&a.substation, "substation", false, "exercise Grunt Camp, Path A and Substation on the chosen --sierra-dam route")
	fs.BoolVar(&a.gruntCamp, "grunt-camp", false, "exercise the camp actors and controls on the chosen --sierra-dam route")
	fs.BoolVar(&a.sierraRoute, "sierra-route", false, "probe Sierra's scripted gates via controlled teleports, saving the observations")
	fs.BoolVar(&a.sierraRevert, "sierra-revert", false, "restore the first checkpoint on --sierra-route and replay the second objective")
	fs.BoolVar(&a.workertownRoute, "workertown-route", false, "check Floodgate opening triggers and saves via controlled placements")
	fs.BoolVar(&a.crowsNestRoute, "crows-nest-route", false, "check Crow’s Nest through Hangar A position 3 with controlled placements and two walks")
	fs.BoolVar(&a.tsavoRoute, "tsavo-route", false, "check Tsavo Highway controls, cavern saves and automatic changes through de")
	fs.BoolVar(&a.covenantRoute, "covenant-route", false, "check the beach and first tower changes on The Covenant")
	fs.BoolVar(&a.arkBowl, "ark-bowl", false, "verify Normal Ark flights and Bowl 1 directly or after --floodgate-exit")
	fs.BoolVar(&a.floodgateExit, "floodgate-exit", false, "continue the Warehouse route, press the Cortana control and check The Ark loads")
	fs.BoolVar(&a.warehouseRoute, "warehouse-route", false, "continue Workertown through the Floodship checkpoint via automatic BSP changes")
	fs.BoolVar(&a.launchers, "launchers", false, "test both Guardian cannons and the main lift with no input")
	// Flags and positionals may interleave, as argparse allows.
	var positional []string
	rest := argv
	for {
		if err := fs.Parse(rest); err != nil {
			if errors.Is(err, flag.ErrHelp) {
				mpbUsage(fs, out)
				return nil, flag.ErrHelp
			}
			return nil, &mpbUsageError{err.Error()}
		}
		rest = fs.Args()
		if len(rest) == 0 {
			break
		}
		positional = append(positional, rest[0])
		rest = rest[1:]
	}
	if a.sierraDam != "" && a.sierraDam != "main" && a.sierraDam != "alternate" {
		return nil, &mpbUsageError{fmt.Sprintf("argument --sierra-dam: invalid choice: '%s' (choose from 'main', 'alternate')", a.sierraDam)}
	}
	if a.sierraDam != "" && a.sierraRoute {
		return nil, &mpbUsageError{"argument --sierra-route: not allowed with argument --sierra-dam"}
	}
	if len(positional) == 0 {
		return nil, &mpbUsageError{"the following arguments are required: socket"}
	}
	a.socket, a.cases = positional[0], positional[1:]
	return a, nil
}

func mpbUsage(fs *flag.FlagSet, out io.Writer) {
	fmt.Fprint(out, "usage: h3-mp-check [flags] socket [cases ...]\n\n"+h3MpCheckDoc+"\nflags:\n")
	fs.SetOutput(out)
	fs.PrintDefaults()
	fs.SetOutput(io.Discard)
}

// mpbLevelNot is true when any case's level is not one of levels.
func mpbLevelNot(cases []string, levels ...string) bool {
	for _, c := range cases {
		_, level, _ := strings.Cut(c, ":")
		ok := false
		for _, l := range levels {
			if level == l {
				ok = true
			}
		}
		if !ok {
			return true
		}
	}
	return false
}

// mpbValidate applies the original's cross-flag rules in order. It returns
// the parser.error message, or "".
func mpbValidate(a *mpbArgs) string {
	if a.firstPerson {
		bad := false
		for _, c := range a.cases {
			if !strings.HasPrefix(c, "halo1:") && !strings.HasPrefix(c, "halo3:") {
				bad = true
			}
		}
		if a.captures == "" || len(a.cases) == 0 || bad {
			return "--first-person requires --captures and explicit Halo 1 or Halo 3 sandbox cases"
		}
	}
	if a.pathB {
		a.substation = true
	}
	if a.substation && a.sierraDam == "" {
		return "--substation needs --sierra-dam main or alternate"
	}
	if a.gruntCamp && a.sierraDam == "" {
		return "--grunt-camp needs --sierra-dam main or alternate"
	}
	if a.sierraRevert && !a.sierraRoute {
		return "--sierra-revert needs --sierra-route"
	}
	if a.sierraRoute || a.sierraDam != "" {
		if a.captures == "" || len(a.cases) == 0 || mpbLevelNot(a.cases, "halo3/010_jungle", "halo3_010_jungle") {
			return "a Sierra probe needs --captures and explicit sandbox:halo3/010_jungle cases"
		}
		a.campaign = true
	}
	type routeRule struct {
		on   bool
		flag string
		stem string
	}
	for _, r := range []routeRule{
		{a.crowsNestRoute, "--crows-nest-route", "020_base"},
		{a.tsavoRoute, "--tsavo-route", "030_outskirts"},
		{a.covenantRoute, "--covenant-route", "100_citadel"},
	} {
		if r.on {
			if a.captures == "" || len(a.cases) == 0 || mpbLevelNot(a.cases, "halo3/"+r.stem, "halo3_"+r.stem) {
				return fmt.Sprintf("%s needs --captures and explicit sandbox:halo3/%s cases", r.flag, r.stem)
			}
			a.campaign = true
		}
	}
	if a.arkBowl {
		stem := "070_waste"
		if a.floodgateExit {
			stem = "050_floodvoi"
		}
		if a.captures == "" || len(a.cases) == 0 || mpbLevelNot(a.cases, "halo3/"+stem, "halo3_"+stem) {
			return fmt.Sprintf("--ark-bowl needs --captures and explicit sandbox:halo3/%s cases", stem)
		}
		a.campaign = true
	}
	if a.floodgateExit {
		a.warehouseRoute = true
	}
	if a.warehouseRoute {
		a.workertownRoute = true
	}
	if a.workertownRoute {
		if a.captures == "" || len(a.cases) == 0 || mpbLevelNot(a.cases, "halo3/050_floodvoi", "halo3_050_floodvoi") {
			return "--workertown-route needs --captures and explicit sandbox:halo3/050_floodvoi cases"
		}
		a.campaign = true
	}
	if a.ledges {
		bad := false
		for _, c := range a.cases {
			if c != "halo3:halo3/zanzibar" && c != "halo3:halo3_zanzibar" {
				bad = true
			}
		}
		if a.campaign || a.launchers || bad {
			return "--ledges needs the Halo 3 sandbox on Last Resort"
		}
		if len(a.cases) == 0 {
			a.cases = []string{"halo3:halo3/zanzibar"}
		}
	}
	if a.gate {
		cases := []string{"halo3:halo3/zanzibar", "halo2:halo3/zanzibar", "halo1:halo3/zanzibar"}
		bad := false
		for _, c := range a.cases {
			c = strings.ReplaceAll(c, "halo3_", "halo3/")
			found := false
			for _, k := range cases {
				if c == k {
					found = true
				}
			}
			if !found {
				bad = true
			}
		}
		if a.campaign || a.launchers || bad {
			return "--gate requires Halo 3 Last Resort in multiplayer"
		}
		if len(a.cases) == 0 {
			a.cases = cases
		}
	}
	if a.campaign && len(a.cases) == 0 {
		return "--campaign requires an explicit sandbox:level"
	}
	if a.launchers {
		if a.campaign || mpbLevelNot(a.cases, "halo3_guardian", "halo3/guardian") {
			return "--launchers requires Halo 3 Guardian in multiplayer"
		}
		if len(a.cases) == 0 {
			a.cases = []string{"halo3:halo3_guardian", "halo2:halo3_guardian", "halo1:halo3_guardian"}
		}
	}
	return ""
}

func runH3MpCheck(argv []string) int {
	a, err := mpbParse(argv, os.Stdout)
	if err != nil {
		if errors.Is(err, flag.ErrHelp) {
			return 0
		}
		fmt.Fprintf(os.Stderr, "usage: h3-mp-check [flags] socket [cases ...]\nh3-mp-check: error: %s\n", err)
		return 2
	}
	if msg := mpbValidate(a); msg != "" {
		fmt.Fprintf(os.Stderr, "usage: h3-mp-check [flags] socket [cases ...]\nh3-mp-check: error: %s\n", msg)
		return 2
	}
	call := mpbCaller(a.h2, a.socket, a.campaign)
	if err := try(func() { call("session.methods", nil) }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	cases := a.cases
	if len(cases) == 0 {
		cases = mpbCases()
	}
	failed := 0
	for _, caseName := range cases {
		err := try(func() { mpbRunCase(call, a, caseName) })
		if err != nil {
			failed++
			fmt.Printf("%s\tFAIL\t%s\n", caseName, oneLine(err.Error()))
		}
	}
	if failed != 0 {
		return 1
	}
	return 0
}

func mpbRunCase(call Call, a *mpbArgs, caseName string) {
	z, distance := run(call, caseName, a.captures, a.campaign, a.jump, a.firstPerson, a.crowsNestRoute)
	if a.tsavoRoute {
		tsavoRoute(call, caseName, a.captures)
	}
	if a.covenantRoute {
		covenantRoute(call, caseName, a.captures)
	}
	if a.sierraDam != "" {
		sierraDam(call, caseName, a.captures, a.sierraDam == "alternate", a.gruntCamp, a.substation, a.pathB)
	}
	if a.sierraRoute {
		sierraRoute(call, caseName, a.captures, a.sierraRevert)
	}
	if a.crowsNestRoute {
		crowsNestRoute(call, caseName, a.captures)
	}
	var openingDoors Arr
	if a.warehouseRoute {
		openingDoors = asArr(get(call("hs.calls", Obj{"builtin": "device_set_position_immediate"}), "calls"))
	}
	if a.workertownRoute {
		workertownRoute(call, caseName, a.captures)
	}
	if a.warehouseRoute {
		warehouseRoute(call, caseName, a.captures, openingDoors)
	}
	if a.floodgateExit {
		floodgateExit(call, caseName, a.captures)
	}
	if a.arkBowl {
		arkBowl(call, caseName, a.captures)
	}
	if a.ledges {
		lastResortLedges(call, a.captures)
	}
	if a.gate {
		lastResortGate(call, caseName, a.captures)
	}
	if a.launchers {
		guardianLaunchers(call, caseName, a.captures)
	}
	fmt.Printf("%s\tPASS\tz=%.3f\twalk=%.3f\n", caseName, z, distance)
}
