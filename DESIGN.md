# Design

Written by hand from the shipped UI (not by the Impeccable documenter).

## Direction
"Cartridge label": a dense desktop shell tinted by the accent hue. Posters lead and chrome recedes. Native feel: custom title bar, no selection on chrome, no browser context menu, keyboard everywhere.

## Tokens (web/src/app.css, set by lib/theme.svelte.ts)
- Colour: OKLCH. One hue (`--hue`) and chroma drive the accent, shell, panels, lines. Themes: dark, light, AMOLED, system. Presets: teal (default), amber, coral, pink, violet, blue, green.
- Density: compact, comfortable, spacious (scales row height and spacing).
- Poster width 110 to 260 px, corner radius 0 to 18 px, text size 12 to 19 px, sidebar full or icons-only, motion on/off.
- Type: a condensed legend face for labels and counters, system UI face for text.
- Status colours (current, planning, completed, paused, dropped) are fixed and independent of accent.

## Components
Title bar, rail, Label (poster card with status band and progress), chips, segmented control, panel, toast, reader overlay.

## Persistence
Appearance in localStorage (`koma.theme`), reader mode in `koma.reader`, everything else in SQLite.
