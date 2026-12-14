// h2-agenthooks: the repository's agent hooks and agent tools, in one
// binary (docs/dev/build-speed.md, "Agent hooks").
//
// Run it through scripts/agent-hook, which builds it into
// ~/Library/Caches/h2recomp/bin/h2-agenthooks when it is missing or older
// than its sources, and lets a hook pass when Go is not installed.
//
//	cargo-guard         PreToolUse: cargo goes through the shared caches
//	lane-no-wait        PreToolUse: lanes never wait and compile only by `cargo check -p`
//	prune-after-build   PostToolUse: sweep the target after a build
//	seed-target WT [SEED]  warm a linked worktree target with registry dependencies
//	ledger-merge O A B  git merge driver for the seam ledgers
//	record SOCKET OUT   record a private local game with sound
//	live-mirror ...     compare two replays with and without a live subscriber
package main

import (
	"fmt"
	"os"
)

func main() {
	cmd := ""
	if len(os.Args) > 1 {
		cmd = os.Args[1]
	}
	args := os.Args[2:]
	switch cmd {
	case "cargo-guard":
		os.Exit(runCargoGuard(os.Stdin, os.Stderr))
	case "lane-no-wait":
		os.Exit(runLaneNoWait(os.Stdin, os.Stderr))
	case "prune-after-build":
		os.Exit(runPruneAfterBuild(os.Stdin))
	case "seed-target":
		exitOn(runSeedTarget(args))
	case "ledger-merge":
		if len(args) != 3 {
			fmt.Fprintln(os.Stderr, "usage: ledger-merge BASE OURS THEIRS")
			os.Exit(2)
		}
		exitOn(ledgerMerge(args[0], args[1], args[2]))
	case "record":
		exitOn(runRecord(args))
	case "live-mirror":
		exitOn(runLiveMirror(args))
	default:
		fmt.Fprintln(os.Stderr, "h2-agenthooks cargo-guard|lane-no-wait|prune-after-build|seed-target|ledger-merge|record|live-mirror")
		os.Exit(2)
	}
}

func exitOn(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
