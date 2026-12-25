# Bundled UI fonts

MiSans VF 4.009 is the only registered UI font on every platform and is used
under Xiaomi’s terms at https://hyperos.mi.com/font/download. The original TTF
is prepared by `scripts/package.py` from the official archive and verified by
SHA-256 (`0ddef90648998900175cfdca9a6f087a2544c182f130b0ad4f7e94a03a115e79`),
then distributed only with the application. For local builds run
`python scripts/package.py --prepare-font` to populate the ignored asset.

Packaging and loading:

- Windows: `scripts/package.py` maps `assets/fonts/MiSansVF.ttf` to the same
  path beside the executable as an NSH resource (`WINDOWS_ASSET_FILES`), read
  as `asset:/fonts/MiSansVF.ttf`; the installer and portable ZIP carry it.
- macOS: the app bundle copies it to `Contents/Resources/MiSansVF.ttf`.
- Linux and unpacked non-Windows payloads: the host registers it from
  `assets/fonts/MiSansVF.ttf` at runtime.

The remaining files stay in the source tree for reference only; they are not
registered by the application and not included in any package.

`NotoSansSC-VF.ttf` is Noto Sans SC version 2.04 (variable weight axis 100–900),
copied unmodified from the Windows font installation.
Copyright 2014–2021 Adobe, with Reserved Font Name 'Source'. Licensed under the
SIL Open Font License 1.1; see `LICENSE-NotoSansSC.txt`. The file's shaper and
copyright metadata remain intact.

SHA-256: `763146584cf0710223441356b4395e279021b0806c196614377a7a0174ae074a`

`Inter-Variable.ttf` is Inter 4.001 from Android-Toolkit's
`src/assets/fonts/inter/Inter-Variable.woff2`. The WOFF2 container was decoded
to TrueType with fontTools, preserving the weight and optical size axes.
Copyright 2020 The Inter Project Authors. See `LICENSE-Inter.txt` (OFL 1.1).

`Geist.ttf` is Geist 1.800 from
https://github.com/google/fonts/tree/main/ofl/geist under the OFL (see
`LICENSE-Geist.txt`). Apple fonts are not redistributed.