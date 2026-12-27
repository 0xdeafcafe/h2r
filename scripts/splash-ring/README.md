Draws the ringworld on Studio's splash and Start Page (`crates/apps/studio/assets/about/ring*.png`), all from noise, and puts Cortana over it for the splash (`splash.png`).
`go run -C scripts/splash-ring . -o ring.png` draws the splash's ring; `-w`, `-h`, `-cx`, `-cy` and `-dist` frame another (`-help` lists them).
`go run -C scripts/splash-ring . -splash cortana.png -ring ring.png -o splash.png` makes the splash from the two. Paths are from `scripts/splash-ring`, or whole.
