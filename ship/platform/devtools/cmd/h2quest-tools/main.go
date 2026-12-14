// Command h2quest-tools holds the Quest host checks that push-game.sh, the
// installer and the portable kit run:
//
//	h2quest-tools check-launch [--after-install]
//	h2quest-tools verify-native [APK] [--pack DIR] [--write-sidecar | --check-sidecar]
//	h2quest-tools verify-transfer ADB FILES PACK INCOMING [prepare]
//
// Failures print one line to stderr and exit 1. H2_QUEST_DIR (set by
// quest-tools.sh) is the ship/platform/quest directory the verify-native
// defaults are taken from.
package main

import (
	"fmt"
	"os"
	"path/filepath"

	"h2recomp/ship/platform/devtools/quest"
)

func fail(err error) {
	if err == nil {
		return
	}
	if exit, ok := err.(quest.Exit); ok {
		fmt.Fprintln(os.Stderr, string(exit))
	} else {
		fmt.Fprintln(os.Stderr, "Could not verify Quest package:", err)
	}
	os.Exit(1)
}

func usage(message string) {
	fmt.Fprintln(os.Stderr, message)
	fmt.Fprintln(os.Stderr, "usage: h2quest-tools check-launch [--after-install]")
	fmt.Fprintln(os.Stderr, "       h2quest-tools verify-native [APK] [--pack DIR] [--write-sidecar | --check-sidecar]")
	fmt.Fprintln(os.Stderr, "       h2quest-tools verify-transfer ADB FILES PACK INCOMING [prepare]")
	os.Exit(2)
}

func main() {
	if len(os.Args) < 2 {
		usage("missing command")
	}
	args := os.Args[2:]
	switch os.Args[1] {
	case "check-launch":
		after := false
		for _, a := range args {
			if a != "--after-install" {
				usage("unrecognized arguments: " + a)
			}
			after = true
		}
		l := quest.Launch{Run: quest.SystemExec, Getenv: os.Getenv, Out: os.Stdout}
		if err := l.Check(after); err != nil {
			if _, ok := err.(quest.Exit); !ok {
				fmt.Fprintln(os.Stderr, "Could not read the headset. Check ADB and the USB connection.")
				os.Exit(1)
			}
			fail(err)
		}
	case "verify-native":
		verifyNative(args)
	case "verify-transfer":
		verifyTransfer(args)
	default:
		usage("unknown command " + os.Args[1])
	}
}

func verifyNative(args []string) {
	root := os.Getenv("H2_QUEST_DIR")
	apk, pack := "", ""
	mode := quest.Full
	set := false
	for i := 0; i < len(args); i++ {
		switch a := args[i]; a {
		case "--pack":
			if i++; i >= len(args) {
				usage("argument --pack: expected one argument")
			}
			pack = args[i]
		case "--write-sidecar", "--check-sidecar":
			if set {
				usage("argument --check-sidecar: not allowed with argument --write-sidecar")
			}
			set = true
			mode = quest.WriteSidecar
			if a == "--check-sidecar" {
				mode = quest.CheckSidecar
			}
		default:
			if apk != "" || (len(a) > 1 && a[0] == '-') {
				usage("unrecognized arguments: " + a)
			}
			apk = a
		}
	}
	if (apk == "" || pack == "") && root == "" {
		usage("the APK and --pack are required outside the repository (H2_QUEST_DIR is unset)")
	}
	if apk == "" {
		apk = filepath.Join(root, "app/build/native/h2quest-game.apk")
	}
	if pack == "" {
		pack = filepath.Join(root, "app/build/native/pack")
	}
	home, _ := os.UserHomeDir()
	n := quest.NewNative(os.Stdout, os.Getenv, home)
	fail(n.Verify(apk, pack, mode))
}

func verifyTransfer(args []string) {
	if len(args) < 4 {
		usage("verify-transfer needs ADB FILES PACK INCOMING")
	}
	if !quest.IncomingName.MatchString(args[3]) {
		fmt.Fprintln(os.Stderr, "Invalid Quest staging name")
		os.Exit(1)
	}
	action := "verify"
	if len(args) > 4 {
		action = args[4]
	}
	t := quest.NewTransfer(args[0], os.Stdout)
	switch action {
	case "prepare":
		fail(t.Prepare(args[1], args[2], args[3]))
	case "verify":
		fail(t.Verify(args[1], args[2], args[3]))
	default:
		usage("unknown verify-transfer action " + action)
	}
}
