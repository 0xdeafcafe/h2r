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

lucide-subset.ttf is Lucide 1.88 (lucide-static 1.88.0, font/lucide.ttf, ISC,
Lucide-LICENSE.txt), cut to the glyphs the icon module (theme::icon) names,
with HarfBuzz's hb-subset (GSUB, GPOS and GDEF dropped):

  hb-subset lucide.ttf --unicodes=<icon codepoints> --no-hinting \
    --drop-tables+=GSUB,GPOS,GDEF --layout-features='' -o lucide-subset.ttf

The codepoints, from font/codepoints.json: E060 E061 E077 E09A E09E E0AC E0BA E0C0
E0D0 E0D1 E0D7 E0DF E0ED E0F6 E0F7 E0F9 E0FE E110 E112 E121 E129 E13C E13D
E149 E14D E151 E152 E158 E15F E160 E167 E181 E18E E193 E198 E1A4 E1AB E1B2
E1B4 E1BF E1C3 E1D5 E1DD E1F2 E1FF E20D E226 E231 E247 E27D E29A E29B E29E E2A0
E2A1 E2B4 E2CC E2D0 E2E5 E2EA E2ED E30B E30C E3A2 E408 E412 E45F E494 E4A0
E4F1 E529 E536 E63F.

Selawik-Regular.ttf, Selawik-Semibold.ttf and Selawik-Semilight.ttf are Selawik
1.01 (github.com/microsoft/Selawik, SIL OFL 1.1, Selawik-LICENSE.txt),
unmodified. They supply line metrics, fallback characters and the large
Semilight title.

Inter-Regular.ttf and Inter-SemiBold.ttf are Inter 4.001 (git-66647c0bb, SIL
OFL 1.1, Inter-LICENSE.txt), the static Latin cut Google Fonts serves
(fonts.googleapis.com/css?family=Inter:400,600&subset=latin, the .ttf each face
links): 230 codepoints, 518 glyphs, unmodified. Studio uses both weights for interface
text. The app icon also uses SemiBold (scripts/ick-icon/render.sh).
