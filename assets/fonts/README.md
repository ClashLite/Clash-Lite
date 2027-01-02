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
