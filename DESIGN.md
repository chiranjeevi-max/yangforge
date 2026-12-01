# YangForge design

When a SONiC snapshot fails validation, the engineer needs the value that
failed, the constraint behind it, and the YANG node that defines it. When
reviewing a change plan, they need to see which dependency puts one operation
before another.

## Mark

Schema fork uses two outlined leaves joined at a stem. Copper marks the
selected leaf. Use the same geometry in the workbench, browser tab, and
README. Check the mark at its 16 px tab size and against both light and dark
surfaces.

## Workbench

- Keep YANG paths and JSON pointers readable and copyable from the inspector.
  Selecting a finding should expose its source value and constraint together.
- Label unsupported constraints and unmapped rows explicitly. Use copper for
  selection and pair severity colors with text.
- Keep the schema outline and finding selection reachable by keyboard. Use
  a visible focus indicator and return focus when a panel closes.
- Apply the same pan and zoom to schema nodes, connector paths, and hit
  targets.
- At phone widths, make the outline and inspector usable without horizontal
  page scrolling. Preserve the selection when moving from a finding to its
  schema node.

The [README walkthrough](README.md) shows the schema and findings with the
steps to open each view. The [frontend architecture](ARCHITECTURE.md#10-frontend)
records the canvas, outline, and layout behavior.
