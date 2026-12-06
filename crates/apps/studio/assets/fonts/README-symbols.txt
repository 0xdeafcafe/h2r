symbols-nerd-subset.ttf is Symbols Nerd Font Mono (NerdFontsSymbolsOnly.zip,
github.com/ryanoasis/nerd-fonts releases), cut to the terminal's private-use
ranges (theme::TERMINAL_SYMBOLS) with fonttools:

  pyftsubset SymbolsNerdFontMono-Regular.ttf --no-hinting --layout-features='' \
    --unicodes=U+E000-F8FF \
    --output-file=symbols-nerd-subset.ttf

Box drawing, block elements, arrows and geometric shapes come from
JetBrainsMono-Regular.ttf: JetBrains Mono 2.304 (JetBrainsMono-2.304.zip,
github.com/JetBrains/JetBrainsMono releases, fonts/ttf, unmodified), which
the code and terminal fonts load first.

Licences: SymbolsNerdFont-LICENSE.txt; JetBrainsMono-LICENSE.txt (SIL OFL 1.1).
H2_TERMINAL_SYMBOLS_FONT=<path> loads another symbol file instead.

lucide-subset.ttf is Lucide 1.88 (lucide-static, lucide.ttf, ISC), cut to the glyphs
the icon module names, plus play, square, skip-back and skip-forward:

  pyftsubset lucide.ttf --unicodes=<icon codepoints> --no-hinting --layout-features="" \
    --output-file=lucide-subset.ttf
