# Kode Emu in another language

Kode Emu opens in American English, whatever the computer is in, and the person
chooses another language in the settings, under their account at the top right. Each language is one
file in `ui/languages/`, and nothing else has to change:

1. Copy `ui/languages/es.json`, the one that always has every text, to
   `ui/languages/<code>.json`. The code is the one of
   [BCP 47](https://www.w3.org/International/articles/language-tags/): `fr`,
   `de`, `pt-BR`.
2. Each line is `"the text in English": "the text in your language"`. Leave the
   left side as it is and write the right one. The first, `"English"`, is what
   your language calls itself: `"Français"`.
3. Keep `{x}`, `{0}`, `{1}` and `{2}`: something goes there, and where in the
   sentence is up to you.
4. Try it: `kode-emu run examples/servo-arm`, open the page at `/ui/` and choose it. A
   change in the file is seen as the page is loaded again.
5. `cargo test -p kode-emu language` says if a text is not Kode Emu's or a `{x}`
   is missing. Then open a pull request.

A text that a file lacks is said in English, so a language that falls behind
goes on working, and one may be sent half done. Numbers are written as each
language does by themselves.

It covers the window, the Mac app's menus and questions, and the library's
parts. The terminal's commands, the logs and what an AI reads are in English
only, and so is the older page (`web/`).

## For whoever adds a text to Kode Emu

Write it in American English where it is said, as `t("…")` in `ui/` and
`app/src/`, or `said!("…")` in `crates/kode-emu/src/`, and in Spanish in
`es.json`. A test fails if the Spanish is missing. The other languages are left
to whoever speaks them.
