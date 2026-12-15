# Medal source art

Our modes' medals, the superbounce family and Incel, drawn natively at
512 × 512 (`<id>-512.png`) and halved (`<id>-256.png`), for banners and other
art: not served (outside `web/public/`) and named by no page. Halo 2's own
medals have no source art here. `cargo xtask gen medals live --out DIR --hires` draws Incel and the bounce medals into `DIR/hires/`. Monster Bounce (`monster-bounce`) is drawn by
`cargo xtask gen medals superbounce --art DIR --only monster-bounce`,
also into `DIR/hires/`. See docs/live/live-server/art/live-art.md, "Stats banners".
