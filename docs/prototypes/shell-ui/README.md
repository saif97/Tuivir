# PROTOTYPE: Shell UI redesign

Throwaway work that lives only on the `prototype/shell-ui` branch. Do not merge it into `master`.

**Question:** what should Tuivir's overall shell look like?

**Answer:** variant **F · Framed**. It has one background and thin rounded frames, with titles and counts set in the border, in the style of a modern lazygit. Side frames always fill the column. The `:` palette and breadcrumbs from A/E remain wanted (#143). D, the home dashboard, is deferred.

Round 1's pick, E (borderless tinted surfaces), was rejected after review: it read as grey slabs with too much muted text.

## Run it

```sh
cargo run --example prototype_shell_ui -- --variant F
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
| `E-recommended.png` | Round-1 pick (rejected): tinted surfaces |
| `F-framed.png` | **The chosen direction** |
| `F-framed-100x24.png` | F on a small terminal: panels shrink and tabs collapse |
| `F-framed-tokyo.png` | F in Tokyo Night |
| `G-sidebar.png`, `H-table.png` | Round-2 alternatives |
| `E-palette.png` | `:` command palette in E |
| `B-confirm.png`, `C-help.png`, `A-palette.png` | Shared overlays |

## Decisions from review, round 2 (2026-12-08)

The user chose **F · Framed**:
- One app background. Thin rounded frames in a single line colour, so every corner matches.
- Titles sit in the top border (`╭ 1 Containers ──── 2/7 ╮`). The focused frame's border and title use the accent colour, and the title is bold.
- Detail View Tabs sit in the details frame's top border (`Overview ─ Logs ─ Stats`), with the active tab in bold accent. On a narrow pane they collapse to the active tab (`Logs 2/6`).
- Details header in the border: Resource name plus a state chip. The meta line underneath reads `image · status · ports`.
- **Side frames fill the column** (lazydocker/lazygit). Each Resource Panel gets the rows its content needs, and spare rows are shared evenly, so there is no dead space below the stack. When space is short, panels shrink from the bottom up but keep a title and one row.
- Selection: a tinted row, bold in the focused frame. Unfocused frames keep a faint tint.
- Footer: a key letter in the accent colour followed by a lower-case description; `: command  ? help` on the right.

## Decisions from review, round 1 (2026-12-08)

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
