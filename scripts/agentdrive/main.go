// h2-agentdrive: scripted drives of a running game over the agent API
// (docs/extensions/agent/agent-api.md), in one binary. Run it through
// scripts/agent-drive. Every drive calls `h2 agent`, so it finds a game the
// way `h2 agent` does (--socket, $H2_AGENT, the default endpoint).
//
//	h3-mp-check          Halo 3 sandbox spawn, movement and campaign route checks
//	h3-showcase          weapons, grenades, movement and vehicles of the Halo 3 sandbox
//	h1-opening-contacts  Halo 1 a30/a50 landing-site collision rays
//	wait-socket          wait for a serve to open its agent socket
//	h1-boot-landing      the campaign landing check of h1-boot-sweep.sh
//	h1-turret-crate-check  a Halo 1 turret with a crate on it, 600 ticks
//	theater-e2e          start a game, end it, watch its film, save it
//	forge-screenshots    capture the Forge player guide
//	repro-mm-hopper      Clanker Doubles matchmaking on a local Live server
//	readme-art           the README header and gameplay WebPs (scripts/readme-art.sh)
//	incursion-run        one neural Incursion run, start to extraction, judged
//	incursion-suite      incursion-run on the three fixed seeds
package main

import (
	"fmt"
	"os"
)

func main() {
	if len(os.Args) < 2 {
		usage()
	}
	args := os.Args[2:]
	var code int
	switch os.Args[1] {
	case "h3-mp-check":
		code = runH3MpCheck(args)
	case "h3-showcase":
		code = runH3Showcase(args)
	case "h1-opening-contacts":
		code = runH1OpeningContacts(args)
	case "wait-socket":
		code = runWaitSocket(args)
	case "h1-boot-landing":
		code = runH1BootLanding(args)
	case "h1-turret-crate-check":
		code = runH1TurretCrateCheck(args)
	case "theater-e2e":
		code = runTheaterE2E(args)
	case "forge-screenshots":
		code = runForgeScreenshots(args)
	case "repro-mm-hopper":
		code = runReproMMHopper(args)
	case "readme-art":
		code = runReadmeArt(args)
	case "incursion-run":
		code = runIncursionRun(args)
	case "incursion-suite":
		code = runIncursionSuite(args)
	default:
		usage()
	}
	os.Exit(code)
}

func usage() {
	fmt.Fprintln(os.Stderr, "h2-agentdrive h3-mp-check|h3-showcase|h1-opening-contacts|wait-socket|h1-boot-landing|h1-turret-crate-check|theater-e2e|forge-screenshots|repro-mm-hopper|readme-art|incursion-run|incursion-suite")
	os.Exit(2)
}
