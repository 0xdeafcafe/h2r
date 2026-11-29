symbols-nerd-subset.ttf is Symbols Nerd Font Mono (NerdFontsSymbolsOnly.zip,
github.com/ryanoasis/nerd-fonts releases), cut to the terminal's ranges
(theme::TERMINAL_SYMBOLS) with fonttools:

  pyftsubset SymbolsNerdFontMono-Regular.ttf --no-hinting --layout-features='' \
    --unicodes=U+2190-21FF,U+2500-26FF,U+2800-28FF,U+E000-F8FF \
    --output-file=symbols-nerd-subset.ttf

Licence: SymbolsNerdFont-LICENSE.txt. H2_TERMINAL_SYMBOLS_FONT=<path> loads another file instead.
