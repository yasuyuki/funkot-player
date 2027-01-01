# UI design and review

Normative UI behaviour is [`spec/04-platform-release-and-ui.md`](../spec/04-platform-release-and-ui.md) (`FP-UI-001` to `FP-UI-006`). Density lower limits are [`spec/ui-density.json`](../spec/ui-density.json). This document indexes that contract, records the current Liner design system, and keeps the informative visual-review procedure.

## Index to the contract

| ID | Topic |
|---|---|
| FP-UI-001 | Screen skeleton: one navigation row, work area, playback bar; panes or tabs by width; wide-screen dock matches Up next |
| FP-UI-002 | Required items and actions, observed through ARIA roles, accessible names and landmarks |
| FP-UI-003 | Control size follows the primary pointer, with the ⋮ override |
| FP-UI-004 | Languages `en` / `ja` / `id`, region fallback, `in` → `id`, native `get_locale` / `set_locale` |
| FP-UI-005 | Failed saves keep the last setting; boundary alert and retry; scan save warning keeps readable tracks |
| FP-UI-006 | Safe area, 200% text without clipping or unreachable controls, JSON density limits |

The framework-independent gate is `tests/ui-contract/`. The current Svelte shell keeps characterization tests in `tests/ui/`, including the Library start budget. `scripts/windows-window.ps1` remains the platform window smoke.

## Current design system

The palette is the Liner one: ink on light paper by default, with a dark variant. Pink marks the current or selected thing, and menus and pickers get an ink outline with a pink offset shadow. Headings use the display font Dela Gothic One and text uses Zen Kaku Gothic New, both bundled.

Roles, spacing and control sizes live in [`src/tokens.css`](../src/tokens.css). Choose colour and geometry from those roles. `.primary` adds emphasis, `.danger` marks destructive actions and `.quiet` reduces fill.

Where an action goes, list-row shape and editor commit models are product design for the current shell. They stay consistent with the contract above; they are not a second copy of it.

## Choose the verification route

Use the smallest existing layer that proves the changed behavior, in this order:

1. Pure/unit/state tests for logic and request construction.
2. Playwright browser tests for navigation, menus, inputs, ordering, displayed
   state, accessibility names and screenshots. Batch the whole flow in one test
   run rather than using Computer Use to click through known steps.
3. Native automation only for a changed Tauri/WebView boundary that the browser
   fixture cannot prove.
4. Visual/UX review of the prepared captures for hierarchy, density, readability,
   discoverability and human interaction feel. Computer Use is appropriate for
   those judgments or a remaining OS/native interaction; record the exact reason.

Reuse `tests/ui/` for Svelte characterization and `tests/ui-contract/` for the framework-independent gate. Prefer native elements with
`getByRole()` or `getByLabel()`, then existing stable semantic selectors.
Add a dedicated test id only when those cannot identify the target reliably.
Do not make screen coordinates or styling classes a new automation contract.
Assert the relevant request payload and resulting frontend state, not merely
that a button could be clicked. Mock replies establish the frontend contract,
not the native implementation.

### Native boundary

The browser fixture proves neither WebView2 rendering nor real Tauri IPC,
on-disk persistence/restart, OS dialogs, audio output or Android device behavior.
Keep existing build/device acceptance for those boundaries. Do not replay
ordinary DOM regression in a second native suite.

## Capture and review

From the repository root, install dependencies and Chromium once:

```sh
npm ci
npx playwright install chromium
```

On Linux, the host must also have the [Playwright Chromium system dependencies](https://playwright.dev/docs/browsers#install-system-dependencies). A normal development host can install them with `npx playwright install --with-deps chromium`; managed hosts use their existing dependency provisioning. Missing libraries are a setup failure, not a visual-review pass.

In the Docker toolchain, the image has the libraries, and `dev.sh` keeps the
browsers in the `funkot-player-playwright` volume. Install once per Playwright
version, then run the tests in any later container or checkout:

```sh
./dev.sh sh -ec 'npm ci; npx playwright install --only-shell chromium'
./dev.sh npx playwright test one-entry --project=desktop
```

Run the existing characterization entrypoint:

```sh
npm run ui:capture
```

Run the contract gate:

```sh
npx playwright test --config=playwright.contract.config.mjs --project=desktop
npx playwright test --config=playwright.contract.config.mjs --project=narrow
```

It writes `artifacts/ui-review` with an HTML report and viewport captures. Inspect affected screens in the desktop and narrow runs, and the
column boundaries when navigation or shell layout changes. Use viewport images
to judge initial occupancy and action reachability; full-page images may supplement
the overall structure. A passing command is rendering evidence, not visual approval.

For each state, check these eight informative criteria:

- The first visual focus matches the main task.
- Primary action is not buried among secondary or rare actions.
- New content does not unnecessarily take space or attention from title, artist, and main action.
- Infrequent operations are not always exposed.
- Controls serving one purpose are not scattered without a reason.
- Information that does not need interaction is not presented as an interactive control.
- Narrow wrapping preserves the action hierarchy.
- Implementation details, internal state, and diagnostics are not overexposed to ordinary users.

Also preserve accessible names, focus indication, keyboard order, readable contrast, usable targets, and clear loading, empty, disabled, and error states where they exist.

A trivial CSS or text change may skip capture only when it is clearly unable to affect layout or interaction hierarchy. This is a review-cost exception, not permission to make a broader fix without review.

The fixture loads the real `App.svelte`, tokens, and singleton store through the existing
`installIpcForTesting` seam before App import. It uses only synthetic tracks and
fixed IPC replies, date, locale, timezone and viewports; no Tauri process, audio,
user files, keys or service is needed. Unknown commands fail visibly.

Run `npm run dev:ui` to open the fixture in a browser without compiling Rust.

`artifacts/ui-review/report/index.html` links to captures under
`artifacts/ui-review/results/`. Keep evidence outside Git by default and link the
reviewed source revision, viewport/state, captures and findings from the task Issue.

Text enlargement in the contract gate means what Android and Windows WebView text zoom do: every font size doubles. Setting only the root font size is not enough; set
`document.documentElement.style.fontSize = "200%"` and
`document.body.style.fontSize = "1rem"`. Designed truncation is allowed only for the semantic exceptions in `spec/ui-density.json`.
