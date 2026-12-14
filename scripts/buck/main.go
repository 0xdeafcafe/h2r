// Command buck keeps the Buck2 build files in step with the Cargo manifests
// and writes the host toolchain section of .buckconfig.local
// (docs/dev/buck.md).
//
//	go -C scripts/buck run . update [--check] [--first-party] [--studio-rules-web]
//	go -C scripts/buck run . configure
package main

import (
	"fmt"
	"os"
)

func main() {
	if len(os.Args) < 2 {
		usage()
	}
	switch os.Args[1] {
	case "update":
		os.Exit(updateMain(os.Args[2:]))
	case "configure":
		os.Exit(configureMain(os.Args[2:]))
	default:
		usage()
	}
}

func usage() {
	fmt.Fprintln(os.Stderr, "usage: buck update [--check] [--first-party] [--studio-rules-web]\n       buck configure")
	os.Exit(2)
}
