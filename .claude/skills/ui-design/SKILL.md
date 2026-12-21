---
name: ui-design
description: Verify or refine funkot-player UI with the project's browser-test and rendered-screen review procedure.
---

# UI design

Use this skill for UI verification and UI, layout, or interaction changes in `funkot-player`. Read [the project UI design and review procedure](../../../docs/ui-design.md) first; it is the single source for principles and the eight visual review criteria.

Inspect the current related screens and entrypoints before designing a change.
Choose the existing shared role in `src/tokens.css` before introducing a size,
colour or component; compare it with the same role in another current screen.
Keep necessary exceptions explicit and tied to the user task.
Before implementation, record:

- the user’s main goal and task sequence;
- primary, secondary, and rare actions;
- the permanent UI area or controls being added;
- the `tests/ui/density.spec.mjs` measurement before and after, when permanent height outside the lists changes.

Choose one recommended UI that serves the stated task. Do not invent a generic platform or unspecified design system. Place each action by its class in the linked document, distinguish displayed metadata from interactive controls, and keep title, artist, and one main action on a row. Use the size of the active input kind from the tokens; do not add another control size.

Follow the linked document's verification order. Use the existing tests to construct states and check behavior in one run; reserve Computer Use for judgments the machine assertions cannot make.

After implementation, run the relevant existing unit tests and `npm run check`. Then use the documented `npm run ui:capture` entrypoint for the affected scenarios and inspect the affected
current screens, using real viewport captures at wide and narrow widths. Check
the column boundaries when relevant. Extend the existing fixture for
uncovered states, using synthetic long names, overflowing lists and relevant
failures. Exercise the new UI path and inspect payloads, selected identity, focus,
Escape/return, short-height action reachability and 200% text with the
clipping and reachability checks in the linked document; capture success and
`toBeVisible` alone do not establish that an action is reachable. For density
changes, compare the same conditions before and after and count first selection
separately from repeated actions. Apply all eight criteria in the linked document; the command and HTML report are evidence of rendering, not human visual approval. A trivial CSS or text change may skip capture only when it clearly cannot affect layout or interaction hierarchy. This exception does not authorize a broader unreviewed fix.

This workflow does not require external design services or large vendored guidelines. Preserve accessible names, focus, keyboard order, contrast, targets, and meaningful UI states.

Record the source revision, checks, reviewed captures and main findings in the task’s result location. Do not declare the affected UI complete with a clear new hierarchy or density problem unresolved; distinguish pre-existing findings outside the task from changes you must fix.
