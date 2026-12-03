# YangForge design

When a SONiC snapshot fails validation, the engineer needs the value that
failed, the constraint behind it, and the YANG node that defines it. When
reviewing a change plan, they need to see which dependency puts one operation
before another.

## Mark

Schema fork uses two outlined leaves joined at a stem. Copper marks the
selected leaf, and it is the only copper in the interface. The light and dark
variants (`web/public/assets/yangforge-mark-{light,dark}.png`) follow the
active theme. Use the same geometry in the workbench, browser tab, and
README. Check the mark at its 16 px tab size and against both light and dark
surfaces.

## Workbench

The workbench is achromatic, in a Light and a Dark theme that share one set
of tokens (`web/src/styles/tokens.css`).

- Primary actions are near-black in Light and near-white in Dark
  (`--action-bg`/`--action-ink`), never coloured. One primary action per header.
- Status is a 6 px dot or a glyph followed by plain text: `● error`,
  `▲ warn`, `? unverifiable`. No pill badges or filled chips. Separate regions
  with 1 px hairlines.
- Unverifiable is its own state and never counts as passed or failed. Show it
  in violet with a 2 px dashed left rule and `?`. When a filter hides
  unverifiable results, say `N unverifiable hidden`.
- Selection uses a 2 px solid ink bar and the selected background, not a
  colour.
- Keep YANG paths and JSON pointers readable and copyable. Selecting a
  finding shows its actual value, allowed constraint, and schema node
  together.
- Canvas colours come from the `--canvas-*` tokens, read again whenever the
  theme changes. Draw code names no colour literal.
- Every surface is reachable by keyboard and has a 2 px focus ring.
  Closing the Modules sheet or a dialog returns focus to the control that
  opened it.
- On desktop the page never scrolls; panes scroll. At phone widths the
  splits stack, with no horizontal page scrolling. Moving from a finding to
  its schema node keeps the selection.
- Motion animates only transform, opacity, and colour, for 100–150 ms.
  Interface audio is off by default and is toggled from the command palette.

The [README walkthrough](README.md) shows each workspace in the reader’s
Light or Dark theme, with the steps to open it. The [frontend architecture](ARCHITECTURE.md#10-frontend)
records the canvas, outline, and layout behavior.
