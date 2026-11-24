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

## Status

- **Mac app**: fully on the tokens. The values are the app's existing
  slate-blue palette, so nothing changed visually.
- **Website**: the variables are available, but the site still uses its own
  navy and lavender values. Moving it onto `--hollow-*` changes how the public
  site looks, so it is a brand decision rather than a refactor.
- **Control panel** (`crates/api/src/panel.html`, `crates/core/src/skin.rs`):
  not wired yet. The panel's script detects dark mode by comparing `--bg`
  with `#16161a`, so switching its palette needs a matching `panel.html`
  change. Add a Rust output to `generate.mjs` when that is done.
