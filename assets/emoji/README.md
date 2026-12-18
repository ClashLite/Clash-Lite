# Emoji

`ClashLiteEmoji.ttf` is a subset of [Twemoji Mozilla v0.7.0](https://github.com/mozilla/twemoji-colr/releases/tag/v0.7.0), renamed to "Clash Lite Emoji" so an installed Twemoji never replaces it. The emoji art comes from [Twemoji](https://github.com/twitter/twemoji) under CC-BY 4.0; the font build is Apache-2.0. See [LICENSE-twemoji.md](LICENSE-twemoji.md).

The app draws every emoji with this font, as its own text run, because Windows' emoji font has no flags and DirectWrite uses only the first family of a list.

To add an emoji, list it in `emoji.txt` and run `python3 scripts/emoji_font.py path/to/Twemoji.Mozilla.ttf`.
