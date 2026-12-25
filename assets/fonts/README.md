# Bundled UI fonts

`NotoSansSC-VF.ttf` is Noto Sans SC version 2.04 (variable weight axis 100–900),
copied unmodified from the Windows font installation for the Windows UI fallback.
Copyright 2014–2021 Adobe, with Reserved Font Name 'Source'. Licensed under the
SIL Open Font License 1.1; see `LICENSE-NotoSansSC.txt`. The file's shaper and
copyright metadata remain intact.

SHA-256: `763146584cf0710223441356b4395e279021b0806c196614377a7a0174ae074a`

`Inter-Variable.ttf` is Inter 4.001 from Android-Toolkit's
`src/assets/fonts/inter/Inter-Variable.woff2`. The WOFF2 container was decoded
to TrueType with fontTools, preserving the weight and optical size axes.
Copyright 2020 The Inter Project Authors. See `LICENSE-Inter.txt` (OFL 1.1).
Geist 1.800 comes from https://github.com/google/fonts/tree/main/ofl/geist
under the OFL (LICENSE-Geist.txt). Outside macOS the macOS-style option
pairs Geist with MiSans VF. Apple fonts are not redistributed.

MiSans VF 4.009 is used under Xiaomi’s terms at https://hyperos.mi.com/font/download.
The original TTF is prepared by scripts/package.py from the official archive,
verified by SHA-256 and distributed only with the application. For local builds
run python scripts/package.py --prepare-font to populate the ignored asset.
