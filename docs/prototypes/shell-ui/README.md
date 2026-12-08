# PROTOTYPE: Shell UI redesign

Throwaway work that lives only on the `prototype/shell-ui` branch. Do not merge it into `master`.

**Question:** what should Tuivir's overall shell look like?

**Answer so far:** variant **E · Recommended**. It is B's borderless, tinted stack with A's breadcrumb line and `:` command palette. D, the home dashboard, needs more design work and is out of scope for now.

## Run it

```sh
cargo run --example prototype_shell_ui -- --variant E
# ←/→ variant · t theme · ↑/↓ row · Tab panel · [ ] detail tab · 1-5 provider
# Enter focus details · : palette · d confirm · ? help · H home (E) · q quit
```

The example uses fake data and touches no Provider. `tests/prototype_shell_baseline.rs` is an ignored test that renders **today's real shell** from fixtures, for comparison.

## Screens

| Image | What it shows |
| --- | --- |
| `0-today.png` | Today's shell, drawn by the real renderer |
| `A-command-center.png` | k9s-style: full-width table, crumbs, details drawer |
| `B-refined-stack.png` | Today's layout, borderless, on tinted surfaces |
| `C-columns.png` | yazi-style Miller columns |
| `D-home-dashboard.png` | Provider cards and an activity feed |
| `E-recommended.png` | **The chosen direction** |
| `E-palette.png` | `:` command palette in E |
| `B-confirm.png`, `C-help.png`, `A-palette.png` | Shared overlays |

## Decisions from review (2026-12-08)

The user kept:
- Tinted surfaces instead of borders.
- Selection shown as a tinted row plus an `▌` accent bar.
- The unfocused Pane fades back.
- State badge and underlined Detail View Tabs in the details header.
- Footer Keybinding chips.
- The breadcrumb line and the `:` palette.

The user rejected:
- **Letter-spaced uppercase panel titles** (`C O N T A I N E R S`). E now uses the plain name plus a count. The final title treatment is still open.
- **Pills with `▐ ▌` half-block caps.** Their corners never matched the surface colour, so they looked faded and off. Chips are now flat, padded background tints.
- **The accordion of Resource Panels**, which wasted space. Panels now stack expanded and each takes only the height its content needs, as Tuivir does today.

Deferred:
- The home dashboard (D). It is a good idea but needs more design work.

## Reviewing visuals without a terminal

```sh
cargo run --example prototype_shell_ui -- --cells /tmp/shell-ui --size 160x48
TERMSHOT_FONTS=/usr/share/fonts/truetype/dejavu python docs/prototypes/shell-ui/termshot.py /tmp/shell-ui/*.cells
```

`termshot.py` needs Pillow and the DejaVu Sans Mono fonts. It draws blocks, braille and box-drawing glyphs geometrically, the way GPU terminals do.
