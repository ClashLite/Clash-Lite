# Country and region flags

4:3 rectangular ISO 3166-1 alpha-2 SVG flags sourced from [lipis/flag-icons](https://github.com/lipis/flag-icons) v7.10.0 under the [MIT License](LICENSE-flag-icons.txt).

- Only 257 ISO 3166-1 alpha-2 lowercase `.svg` files (`640×480` viewBox) are kept here; non-ISO subdivisions and upstream demo/build files are excluded.
- `meta.json` holds compact `[continent, english_name, chinese_name]` records for offline search and geographic grouping in the Proxy Groups region selector.
- At build time, `build/flags.rs` compresses each SVG individually with zlib into `$OUT_DIR/flags.bin`; at runtime, `src/ui/flags.rs` inflates and rasterizes only visible flags on demand using `resvg` (no runtime network requests or startup batch parsing).
