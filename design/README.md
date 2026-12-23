# grim — dashboard UI design

Interactive mock: [`dashboard.html`](dashboard.html) — open it in a browser. Fully clickable:
Start/Stop dictation runs a simulated recording with a live waveform and typing transcript, the
sidebar switches views, language chips / model / trigger / mode / toggles all respond, search filters,
`Ctrl K` focuses search, `Esc` cancels a recording.
Deep links for screenshots: `?view=settings`, `?view=history`, `?demo=recording`.

Screenshots: [`shots/mock-dictation.png`](shots/mock-dictation.png), [`shots/mock-recording.png`](shots/mock-recording.png),
[`shots/mock-settings.png`](shots/mock-settings.png), [`shots/mock-history.png`](shots/mock-history.png).

Reference shots (local only, not committed): `refs/acti.png`, `refs/atlas.png`.

## What was taken from where

| Source | Taken |
|---|---|
| **Acti — AI Voice Dictation Dashboard** (EASIN ARAFAT) | The whole information architecture and proportions: warm off-white canvas, 250 px sidebar with brand mark + "local" tag, nav chips, model list, status footer; page header with search + secondary button + one black primary button; two-column hero console + 3 stat cards; recent list rows with circular mic glyphs; the pill waveform with a dark and a light circular button; language chips and a soft select pill. |
| **Atlas — AI Voice Dashboard** (Halo Design Studio / AR Wasil) | Typographic restraint: large tight-tracked headings, generous whitespace, almost monochrome, hairline dividers, and the inline pastel tags for language labels (`English` blue tint, `हिन्दी` rose tint) in list rows. |
| **grim itself** | Model list with real file sizes; keycaps for the Copilot chord (`Shift` `Win` `F23`); "Average response" stat instead of a made-up accuracy percentage; honest copy ("Nothing leaves this machine", "mock" toasts). |

## Design tokens

| Token | Value | Use |
|---|---|---|
| `--stage` | `#F1F0EC` | canvas behind the window (in the real app the sheet *is* the window) |
| `--sheet` / `--side` | `#FFFFFF` / `#FAF9F6` | main surface / sidebar |
| `--ink` → `--ink-4` | `#16150F` `#4B4941` `#8A877D` `#AEABA0` | text hierarchy, warm near-black |
| `--line` / `--line-soft` | `#ECEAE4` / `#F2F1EC` | hairlines, card borders, row dividers |
| `--fill` | `#F4F3EF` | icon wells, idle pills, kbd hints |
| accent green | `#237A4C` on `#E8F4EC` | delta pills, ready dot |
| accent rose | `#A63E73` on `#FAEEF4` | हिन्दी tag, language note |
| accent blue | `#3A62A8` on `#EDF3FB` | English tag |
| radii | 22 sheet · 16 card · 10 controls · 999 pills | |
| type | Inter 12–27 px; headings 650 weight, −0.027 em tracking; values tabular | |
| elevation | `0 1px 2px rgba(22,21,15,.03)` cards; one deeper shadow on the waveform pill only | |

## Fitting it into grim without losing the low-memory promise

The mock is HTML for speed of iteration; the real window should be **native `egui`/`eframe`**
(pure Rust, `glow` OpenGL backend, no WebView). Rationale:

| Option | Idle when closed | While dashboard open | Exactness to mock | Effort |
|---|---|---|---|---|
| **egui window created on demand** (recommended) | unchanged (~4–10 MB, 0% CPU) | ≈ +35–60 MB, ~0% CPU when not animating | high — same layout, fonts, colors; soft shadows approximated with painter | medium |
| Tauri / WebView2 reusing this HTML | unchanged if window destroyed | ≈ +100–180 MB, several WebView2 processes | pixel-exact | medium, heavier build |
| Win32 + Direct2D hand-drawn | unchanged | ≈ +10–20 MB | high but every widget is manual | high |

Rules that keep it honest:

- The dashboard is **not created at launch**. It opens from `grim --ui`, the tray menu ("Open grim"),
  or double-clicking a second instance; it is a separate thread running `eframe::run_native` that
  exits (and frees its GL context, fonts, textures) when the window closes.
- No repaint loop while idle: egui repaints on input; request repaint only while recording drives the
  waveform (~30 fps for that second) or for the live transcript caret.
- Bundle **Inter** (OFL) static Regular/Medium/SemiBold/Bold; icons as ~18 small PNG/SVG-path glyphs
  loaded once (~1 MB textures) — no icon fonts, no image crates, no web fonts at runtime.
- History list virtualized (`ScrollArea::show_rows`), history file capped (10k entries / 16 MiB / 7 days).
- The always-on-top **recording pill** (the Acti waveform pill while you're in another app) is a small
  frameless, transparent, click-through second viewport (~420×64) shown only while listening; waveform
  bars are driven by the RMS/peak values already computed from the mic buffer. `Esc` cancels.

## What the real window needs behind it

| Mock element | Real source |
|---|---|
| Recent dictations, History, "Words dictated", "Time saved" | new `history.jsonl` in the config folder: `{ts, text, app, ms, audio_ms, transcribe_ms, model, language}`; `app` = foreground window process at key-release (`GetForegroundWindow` + `GetWindowThreadProcessId`) |
| "Average response" + "per clip · base" | `transcribe_ms / 1000` and `transcribe_ms / audio_ms` from the worker's timing, last 30 days |
| Language chips / settings | `model.language` in `grim.toml`, applied on next clip |
| Models list / Model card | files in `models/` + `[model] path`; selecting reloads the worker (frees old context) |
| Trigger chips / key display | `hotkey.trigger`; "Custom combo…" opens a tiny press-a-chord capture that calls `Trigger::parse` |
| Mode segmented control | `hotkey.mode` |
| Paste / Type, Restore clipboard | `output.method`, `output.restore_clipboard` |
| Unload when idle | `model.unload_after_minutes` (needs the idle-unload timer in the ASR worker) |
| Audio card, WAV dump | `audio.device`, `audio.wav_dir` |
| Start / Stop dictation button | sends the same events the hotkey hook sends into the orchestrator; cancel = new `Cancel` hotkey event (Esc while recording) |
| Status footer "Ready / Listening…" | orchestrator state broadcast on a watch channel |

## Build order

1. **UI-1 (done)** — history persistence + stats in the core; tray icon (menu: Open Grim, Start/Stop,
   Quit); `--ui` opens the egui dashboard on the Dictation view; Close frees it. Measured: idle RSS
   11.8 MB before any dashboard, 84.5 MB with it open, 51 MB working set after closing (the GL driver
   stays mapped), idle CPU ~0%.
2. **UI-2 (done)** — Settings view bound to `grim.toml` with live apply + "Reset"; custom trigger
   capture. Edits are kept in a draft and written on Save; chips in the Dictation view and the model
   list in the sidebar apply immediately.
3. **UI-3 (not done yet)** — recording pill viewport with live RMS waveform, click-through, Esc
   cancel. The dashboard's hero pill already shows the live waveform while the window is open; the
   always-on-top pill over other apps is still to build.
4. **UI-4 (done)** — History view (search, copy, delete), `Ctrl K`, empty states, day grouping.
5. **UI-5 (done)** — Models view inspired by BakBak's model manager: searchable table with
   DOWNLOADED / AVAILABLE sections, DISK / RAM columns, "In use" badge, use, delete (second click),
   and background downloads via `curl.exe` with a progress bar and cancel.

## Implementation notes (egui 0.38)

Source lives in `src/ui/`: `mod.rs` (app shell, sidebar, popups, about), `theme.rs` (tokens,
fonts, hand-drawn widgets), `icons.rs` (vector icons), `dictation.rs`, `history.rs`, `settings.rs`,
`rows.rs` (shared list rows).

- The window is a single eframe viewport created by a manager thread only when requested;
  `App::ui` is the 0.38 entry point. No repaint loop while idle, ~30 fps only while recording.
- Everything is painted on egui painters (no default widgets except the search `TextEdit`), so the
  layout follows the mock exactly: 250 px sidebar, 16 px cards, hairline borders, pill chips.
- Inter (4 static weights) + Noto Sans Devanagari are embedded; no icon font, no image crates.
- Responsive: below 1000 points the sidebar collapses to icons, stats become a row, the header
  drops its subtitle and secondary button, and Settings becomes one column.
- `Ctrl K` focuses search, `Esc` cancels a recording / closes popups.
