// Command h2steamos holds the SteamOS deploy tools Buck runs:
//
//	h2steamos run --package DIR --disc ISO --devkit-utils DIR [--device HOST] [--no-launch] [--env K=V]... [h2 play args]
//	h2steamos fetch-devkit-utils URL SHA256 OUTDIR
package main

import (
	"errors"
	"fmt"
	"os"

	"h2recomp/ship/platform/devtools/steamos"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: h2steamos run|fetch-devkit-utils ...")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "run":
		o, err := steamos.ParseRun(os.Args[2:])
		if errors.Is(err, steamos.ErrHelp) {
			fmt.Print(steamos.Usage)
			return
		}
		if err != nil {
			fmt.Fprint(os.Stderr, steamos.Usage)
			fmt.Fprintf(os.Stderr, "h2steamos run: error: %v\n", err)
			os.Exit(2)
		}
		if err := steamos.Deploy(o); err != nil {
			fmt.Fprintf(os.Stderr, "steamos: error: %v\n", err)
			os.Exit(1)
		}
	case "fetch-devkit-utils":
		if len(os.Args) != 5 {
			fmt.Fprintln(os.Stderr, "usage: h2steamos fetch-devkit-utils URL SHA256 OUTDIR")
			os.Exit(2)
		}
		if err := steamos.FetchDevkitUtils(os.Args[2], os.Args[3], os.Args[4]); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
	default:
		fmt.Fprintln(os.Stderr, "unknown command "+os.Args[1])
		os.Exit(2)
	}
}
