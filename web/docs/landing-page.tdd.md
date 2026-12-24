# TDD Evidence Report — Grim 3D Landing Page

## 1. Source Plan & Scope

Journeys were derived directly from the user request (`need landing page for grim using 3js use the ecc skills ... for grim`) and grounded in Grim's repository files (`src/ui/theme.rs`, `src/icon.rs`, `src/overlay.rs`, `src/postprocess.rs`, `src/mcp.rs`, `src/server.rs`, `docs/EVALUATION.md`, `docs/eval-results.json`, and `README.md`).

## 2. User Journeys

1. **Visitor chooses platform & downloads Grim**: Detect OS from UA (`windows`/`linux`/`macos`), switch CTAs cleanly, and copy the quick check / install command.
2. **Visitor interacts with the 3D Acoustic Chamber**: Switch modes (`Idle`, `Dictation`, `Vulkan Burst`, `Meeting Dual-Stream`), hold/release the sculpted Copilot keycap button, optionally enable browser-only microphone input, or gracefully see fallback UI when WebGL is disabled.
3. **Visitor tests Grim's deterministic voice post-processor**: Load presets or type spoken text with English/Hindi fillers, loops, spoken URLs, inline edits, spoken lists, and commands; verify exact clean text and extracted `CommandAction`.
4. **Visitor explores quantitative evaluation benchmarks**: View 3D pillars synced with the 6-row empirical table, switch metrics (`Decode (ms)`, `RTF`, `Peak RSS (MB)`, `Load (ms)`), and inspect ablation callouts.
5. **Developer inspects architecture, MCP, HTTP API, CLI, & install commands**: Navigate accessible keyboard tablist (`ArrowLeft`/`ArrowRight`/`Home`/`End`), copy snippets, and toggle native dashboard screenshots (`Ready` / `Listening live`).
6. **Mobile & keyboard user navigates safely**: Zero horizontal overflow across `1440px`, `768px`, and `375px`; first `Tab` focuses skip link; `Escape` closes the mobile menu drawer and returns focus.

## 3. RED → GREEN Evidence

- **RED gate (`npm test` before creating `src/core/*` and `src/data/*`):**
  - Exit code `1`: `Test Files 4 failed (4)` (`Cannot find module '../../src/data/benchmarks.ts'`, `platformDetect.ts`, `sceneMath.ts`, `voiceSimulator.ts`).
- **Intermediate TDD catch (`npm run test:coverage`):**
  - `2 failed | 21 passed` in `voiceSimulator.test.ts` because `contextAware: true` intentionally stripped trailing periods from short lines; updated those two assertions to pass `contextAware: false` while testing short-chat period stripping explicitly.
- **Final GREEN + Coverage (`npm run test:coverage`):**
  - Exit code `0`: `Test Files 4 passed (4)`, `Tests 23 passed (23)`.
  - Coverage (`@vitest/coverage-v8` over `src/core/**/*.ts`, `src/data/**/*.ts`):
    - **Statements:** `99.38%` (threshold `80%`)
    - **Branches:** `95.32%` (threshold `80%`)
    - **Functions:** `100%` (threshold `80%`)
    - **Lines:** `99.38%` (threshold `80%`)

## 4. Test Specification

| # | Guarantee | Test File | Type | Result | Evidence |
|---|---|---|---|---|---|
| 1 | All 6 benchmark configs and design budgets match `docs/eval-results.json` & `README.md` | `tests/unit/benchmarkMetrics.test.ts` | unit | PASS | `npm run test:coverage` |
| 2 | Vulkan speedup computes `5.55×` (`beam=5`) and `7.14×` (`fast_local beam=1`); RTF classifies accurately | `tests/unit/benchmarkMetrics.test.ts` | unit | PASS | `npm run test:coverage` |
| 3 | Bar normalization stays in `[0.08, 1]` without mutating inputs; handles empty/zero arrays; empty summary throws | `tests/unit/benchmarkMetrics.test.ts` | unit | PASS | `npm run test:coverage` |
| 4 | Post-processor strips annotations, drops hallucinations (including post-filler `"um thank you."`), removes EN/HI fillers, collapses loops | `tests/unit/voiceSimulator.test.ts` | unit | PASS | `npm run test:coverage` |
| 5 | Spoken URLs normalize cleanly without merging trailing prose (`docs.rs/tokio please`); ellipsis preserved | `tests/unit/voiceSimulator.test.ts` | unit | PASS | `npm run test:coverage` |
| 6 | Inline corrections (`wait no`, `scratch that`), spoken lists, and commands (`SendNow`, `SendAfter`, `StartMeeting`, `StopMeeting`, `UndoLast`) extract accurately | `tests/unit/voiceSimulator.test.ts` | unit | PASS | `npm run test:coverage` |
| 7 | Scene math matches `overlay.rs` RGB auras, bounds bar amplitudes to `[0.1, 1]`, computes counter-phase dual waves, settles damped spring, honors reduced motion | `tests/unit/sceneMath.test.ts` | unit | PASS | `npm run test:coverage` |
| 8 | Platform detection excludes Android UA from desktop Linux and maps Windows/Linux/macOS CTAs to verified Grim URLs | `tests/unit/platformDetect.test.ts` | unit | PASS | `npm run test:coverage` |
| 9 | Zero console/page/network errors, landmarks/H1/alt checks, both Three.js canvases mounted | `tests/e2e/landing.spec.ts` | e2e | PASS | `npx playwright test` |
| 10 | OS switcher, Hold-to-Dictate, meeting dual-stream, Voice Lab, dashboard toggle, benchmark metric/row sync, `ArrowRight` tab keyboard nav | `tests/e2e/landing.spec.ts` | e2e | PASS | `npx playwright test` |
| 11 | Zero horizontal overflow at `1440px`, `768px`, `375px`; skip link focuses on first `Tab`; `Escape` closes mobile drawer & restores focus | `tests/e2e/landing.spec.ts` | e2e | PASS | `npx playwright test` |
| 12 | Graceful fallback visible on **both** Hero and Benchmark stages with zero page errors when WebGL is unavailable | `tests/e2e/landing.spec.ts` | e2e | PASS | `npx playwright test` |

## 5. Coverage & Known Gaps

- **Uncovered lines (2 edge lines each):** `src/core/benchmarkMetrics.ts` lines 65–66 (defensive post-sort guard already implied by `entries.length === 0` check) and `src/core/voiceSimulator.ts` lines 95–96 (single-item fallback inside spoken list regex).
- **UI/WebGL modules (`src/ui/*`, `src/scene/*`):** Covered via Playwright E2E and visual screenshot inspection rather than unit V8 coverage; `Live Mic` browser permission prompt is not triggered in headless CI.
- **Dev toolchain audit note:** `npm audit --omit=dev` reports **0 vulnerabilities**. `npm audit` reports 7 dev-only advisories under `vitest@3.2.7` / `tinypool@1.1.1` (not bundled in `dist/`); upgrading to `vitest@5.x` is a breaking major deferred outside this landing page scope.
