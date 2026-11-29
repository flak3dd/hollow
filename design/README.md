# Design tokens

`tokens.json` is the one source for Hollow's colours (dark and light), fonts,
spacing scale and corner radii. Edit it, then run:

```sh
node design/generate.mjs          # rewrite the generated files
node design/generate.mjs --check  # fail if a generated file is out of date (CI)
```

Generated files (do not edit by hand):

| Output | Used by |
|---|---|
| `apps/HollowApp/Sources/HollowApp/DesignTokens.swift` | `Palette` in `DesignSystem.swift` (every app colour) |
| `website/client/src/design-tokens.css` | `--hollow-*` CSS variables, imported by `website/client/src/index.css` |
| `crates/core/src/design_tokens.rs` | The control panel skin (`crates/core/src/skin.rs`) and the browser theme accent |
| `apps/HollowWindows/src/Hollow.Core/DesignTokens.cs` | The Windows client: its accent brush and page colour, and `SkinAccents` (shows `indigo` as "Hollow blue") |

## Status

- **Mac app**: fully on the tokens.
- **Windows client**: its accent brush and page background come from the
  generated `DesignTokens.cs`; the skin picker shows the `indigo` accent as
  "Hollow blue". Its other surface and border greys are still its own.
- **Control panel**: its palette (page, sections, text, status colours) and its
  default accent come from the tokens, in both light and dark. The default
  accent keeps the wire name `indigo` so saved skins and every client keep
  working; the panel and the Mac app show it as "Hollow blue". The other
  accents (teal, amber, rose, moss, slate) are optional choices. The panel
  reads the selected theme and accent from `--skin-theme` / `--skin-accent`
  rather than comparing colour values.
- **Website**: always dark, so it uses the scheme-fixed `--hollow-dark-*`
  copies. Its `--accent` is `--hollow-dark-accent`, and its accent tints are
  `color-mix()` of that one value. Its page backgrounds come from the tokens
  too: `bg.deep` (the page) and `bg.deep.raised`, plus the shared `bg.base`
  and `bg.inset` for translucent panels, aliased as `--night`,
  `--night-raised`, `--navy` and `--navy-inset`. `manifest.json` and the
  pre-render style in `index.html` cannot read CSS variables, so they repeat
  the `bg.deep` value; `server/designTokens.test.ts` keeps them in step.
  Borders and text greys are still the site's own.
