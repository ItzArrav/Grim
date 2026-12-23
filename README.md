# Grim — low-memory dictation for Windows

Hold a key, talk (English, Hindi, or Hinglish), release, and the text lands in whatever app has focus.
Local-only (whisper.cpp), no telemetry, no WebView, no async runtime. Built to idle at a few MB and
burst CPU only for the second or two it takes to transcribe a clip.

## Download

**[Download Grim for Windows](https://github.com/ItzArrav/Grim/raw/main/dist/grim.exe)** - single `.exe`, no install. Just run it.

The binary is committed at [dist/grim.exe](dist/grim.exe), so the link always serves the latest build
in this repo. Put it in a folder you own (next to `grim.toml` and a `models` folder), or just run it
and download models from the Models page. The file name stays `grim.exe` (Windows file names are
conventionally lowercase); the app itself is **Grim**.

> Status: **Phase 2** — dictation, tray icon, history and the on-demand dashboard work end to end.
> See [Roadmap](#roadmap).

## What it does today

- Global hotkey via a low-level keyboard hook (`WH_KEYBOARD_LL`), configurable trigger and mode
  (push-to-talk or toggle), Copilot key supported out of the box; rebindable live from the dashboard.
- Lazy microphone capture (`cpal`), mono downmix, 16 kHz resample, too-short + silence clip filtering.
- Lazy-loaded whisper model, one persistent context/state, single worker thread at below-normal priority;
  the model can be swapped or unloaded after idle time without restarting.
- **Optional cloud engine** for maximum accuracy on slow CPUs: any OpenAI-compatible
  `/audio/transcriptions` endpoint (Groq's free tier by default), with the API key editable in Settings.
- **Tray mic indication**: the tray icon gets an orange dot (and "listening" tooltip) while the
  microphone is open, blue while transcribing, and the release build is a GUI app with no console.
- Text injection: clipboard paste (with clipboard restore) or SendInput unicode typing.
- Text cleanup: strips `[BLANK_AUDIO]`-style annotations and silence hallucinations, removes filler words ("um", "uh", "hmm", ...), literal replacements.
- **Tray icon** (Open Grim / Start-stop dictation / Quit) and a **single instance**: launching `grim.exe`
  again just opens the dashboard of the running copy.
- **On-demand dashboard** (`--ui`, tray, or second launch): native `egui`/`eframe` window with
  Dictation, History and Settings views; closing it frees its memory again.
- **History + stats**: every dictation is appended to `history.jsonl` next to `grim.toml`
  (words dictated, time saved, average response, search, copy, delete).
- Optional WAV dump per clip (for building a test corpus), `--file` replay mode, `--list-devices`,
  and `--sniff-keys` (prints the raw key chord your Copilot key sends, without swallowing it).

## Quick start

```powershell
. .\scripts\dev-env.ps1              # adds Rust, MinGW gcc, LLVM/libclang, CMake to PATH (this shell only)
.\scripts\fetch-model.ps1            # downloads ggml-base-q5_1.bin (default)
cargo test
cargo build --release
.\target\release\grim.exe            # tray app: creates grim.toml on first run, then listens for the hotkey
.\target\release\grim.exe --ui       # opens the dashboard (same for a second launch while running)
```

Check that the engine works without a microphone:

```powershell
.\scripts\bench.ps1 -Wav testdata\jfk.wav   # prints transcript, timing and peak memory
.\target\release\grim.exe --list-devices
```

### Build prerequisites (this machine)

| Need | What was installed |
|---|---|
| Rust | already present: `stable-x86_64-pc-windows-gnu` |
| C/C++ compiler + make | WinLibs POSIX UCRT (`winget install BrechtSanders.WinLibs.POSIX.UCRT`) |
| libclang (for bindgen) | LLVM (`winget install LLVM.LLVM`) |
| CMake | bundled in WinLibs (Kitware.CMake is also installed) |

**Why `vendor/whisper-rs-sys` exists:** the upstream crate passes the MSVC-only `/utf-8` flag to g++
on Windows, emits `ggml.a` without a `lib` prefix (rustc's GNU linker can't find it), and links
libstdc++ dynamically. The vendored copy (wired in via `[patch.crates-io]`) fixes all three so the
release binary is a single self-contained `grim.exe` (no DLLs to ship). On an MSVC toolchain the
patches are no-ops.

## The dashboard

`grim.exe --ui` (or the tray icon, or launching grim a second time) opens a native egui window. It is
created only when asked for and destroyed when closed, so the background app keeps its few-MB idle
footprint. Everything is stored next to the app, nothing is uploaded.

| View | What it shows / does |
|---|---|
| **Dictation** | Hold/press hint for the current hotkey, live waveform + timer while recording, cancel (Esc) and start/stop, the last transcript, language chips (Auto / English / हिन्दी), output method, words dictated, time saved, average response, recent dictations. |
| **History** | Every dictation grouped by day; search (`Ctrl K`), click a row to copy, `⋮` menu to copy or delete, double-confirm clear. |
| **Models** | Downloaded models with disk, RAM estimate and an "In use" badge; search; use / delete (second click confirms); AVAILABLE section with one-click downloads (live progress, cancel). Downloads use the `curl.exe` that ships with Windows, so no HTTP stack is added. |
| **Settings** | Trigger presets + live chord capture, mode, output method, clipboard restore, language, model picker, unload-when-idle, microphone, WAV dumping. Changes apply immediately and are written to `grim.toml` (Save) or discarded (Reset). |

The layout is responsive: below ~1000 points wide the sidebar collapses to icons, the stats move under
the hero as a row and the settings columns stack. The window sizes itself to the monitor on first open.

## Configuration (`grim.toml`)

Created automatically in the working directory (or pass `--config <path>`). Relative model paths
resolve against the config file's folder.

```toml
[hotkey]
trigger = "copilot"        # copilot | right_ctrl | capslock | f13..f24 | pause | any combo e.g. "ctrl+alt+space"
mode = "push_to_talk"      # push_to_talk (hold) | toggle (press to start, press again to stop)

[model]
engine = "local"           # local (whisper.cpp here) | cloud (see [cloud])
path = "models/ggml-base-q5_1.bin"
language = "auto"          # auto | en | hi
threads = 4                # 4 is the sweet spot; more threads barely help and steal CPU
unload_after_minutes = 0   # 0 = keep resident; >0 unloads the model after N idle minutes
flash_attn = false         # true = ~25% less RAM but ~1.8x slower on CPU (measured)
use_gpu = true             # use the GPU when the build supports it (falls back to CPU)
beam_size = 5              # 1 = greedy (fastest); >1 = beam search, more accurate, ~13% slower

[cloud]                    # only used when [model] engine = "cloud"
url = "https://api.groq.com/openai/v1/audio/transcriptions"
model = "whisper-large-v3-turbo"
api_key = ""               # Groq (free tier) or OpenAI key; stored in grim.toml, editable in Settings

[output]
method = "paste"           # paste (clipboard + Ctrl+V) | type (SendInput unicode)
restore_clipboard = true

[audio]
device = ""                # substring of mic name; empty = system default (see --list-devices)
max_seconds = 120
wav_dir = ""               # e.g. "clips" to dump every recording as 16 kHz WAV

[text]
initial_prompt = ""        # leave empty for auto language (see Hindi notes)
replacements = []          # e.g. [["grimp", "grim"], ["whisper flow", "WhisperFlow"]]
remove_fillers = true      # drop "um", "uh", "hmm", "ah", ... (English + Hindi)
fillers = []               # extra whole words to drop, e.g. ["basically", "matlab"]
```

### Hotkey presets

| `trigger` | Keys | Notes |
|---|---|---|
| `copilot` | F23 with any modifiers | The Copilot key on Windows 11 laptops. Firmware sends different chords (Win+Shift+F23, Shift+F23, Win+F23 ...), so this preset fires on F23 whatever is held. Only F23 is swallowed; Win/Shift still work normally. If your key sends Win+C instead, see the section below. |
| `right_ctrl` | Right Ctrl | Swallowed completely (no longer usable as a Ctrl modifier). |
| `capslock` | Caps Lock | Swallowed, so Caps Lock stops toggling. |
| `f13` … `f24` | Function keys | Useful after remapping the Copilot key to F24 with SharpKeys (`Scancode Map`). |
| `pause`, `scroll_lock` | those keys | Safe single keys rarely used on laptops. |
| `ctrl+alt+space` etc. | any combo | Modifiers + one key (letters, digits, f1–f24, space, enter, tab, insert, delete, home, end, pgup, pgdn, pause). |

### The Windows "Customize Copilot key on keyboard" setting

Windows 11 Settings → Bluetooth & devices → Keyboard has a **Customize Copilot key on keyboard**
dropdown (subtitle: "Choose what happens when you press the Copilot key or Windows logo key + C").
Two things to know:

- That dropdown only lists packaged (MSIX/Store) apps such as Search or Copilot — grim won't appear
  there, and it doesn't need to. Leave it on whatever you like (Search is fine). grim's low-level hook
  runs before the shell turns the chord into "open Search", so with `trigger = "copilot"` the key is
  swallowed and grim records instead. Pressing the key will not bring up Search or Copilot.
- Different laptops/firmware report the Copilot key differently. Most send **Win+Shift+F23** (grim's
  `copilot` preset), but some surface it as **Win+C** (hence the Settings subtitle). Check yours:

```powershell
.\target\release\grim.exe --sniff-keys
# press the Copilot key once, then Win+C, then Ctrl+C to quit
```

The sniffer prints every key down/up with its virtual key, scan code and held modifiers, without
swallowing anything, and marks the line that matches your configured trigger. What you want to see:

```
down  LShift  ...  mods=[]
down  LWin    ...  mods=[Shift]
down  F23     vk=0x86  scan=0x??  flags=0x00  mods=[Shift+Win]   <-- MATCHES trigger (win+shift+f23)
```

If instead the Copilot key logs `C down ... mods=[Win]` (no F23 at all), either set
`trigger = "win+c"` (this takes over the Win+C shortcut system-wide) or remap the key with
SharpKeys (`Scancode Map`) to `F24` and set `trigger = "f24"`. If the key produces nothing at all in
the sniffer, it is handled below the keyboard hook (firmware/DirectInput); use `f24` after remapping,
or pick `right_ctrl` / `capslock`.

## Models (English + Hindi need **multilingual** models — no `.en` suffix)

Measured with `scripts/bench.ps1` on this machine (Ryzen 7 7735HS, 4 threads, 11 s clip, `--file` replay;
timings vary ±20% run to run):

| Model file | Size | Peak working set | Transcribe 11 s | Real-time factor |
|---|---|---|---|---|
| `ggml-tiny-q5_1.bin` | 31 MB | 188 MB | ~1.6 s | 0.14× |
| **`ggml-base-q5_1.bin` (default)** | 57 MB | 260 MB | 2.9–3.4 s | 0.26–0.31× |
| `ggml-base-q8_0.bin` | 78 MB | 281 MB | ~2.8 s | 0.26× |
| `ggml-small-q5_1.bin` | 181 MB | 499 MB | 9–12 s | 0.8–1.1× |
| `ggml-small-q5_1.bin`, `flash_attn = true` | 181 MB | 362 MB | 13–16 s | 1.2–1.5× |
| `ggml-large-v3-turbo-q5_0.bin` | 547 MB | 1058 MB | ~42 s (10 s clip) | 4.3× |

- **Hindi quality vs speed:** `base` is decent for English and passable for Hindi; `small` is clearly
  better for Hindi/Hinglish but is ~4× slower on this CPU. Try `base` first, switch to `small` only
  if Hindi accuracy matters more than latency (or wait for the Phase 5 engine evaluation).
- **Short clips are cheap:** the encoder window is capped to the clip length (+1 s), so a 7 s
  dictation no longer pays for whisper's fixed 30 s window. On a 10 s clip that was 2.4 s for
  `small` (was 5.6 s) and 8.8 s for `large-v3-turbo` (was 25 s).
- **Threads:** on this 8-core CPU `threads = 8` was ~1.6–1.7× faster than 4 for both `small` and
  `large-v3-turbo` (12 threads was slower than 8). Greedy decode (`beam_size = 1`) did not help the
  large model; `flash_attn = true` was slower but used ~20% less RAM.
- **Large V3 Turbo** is the most accurate local option, but at ~4.6× the time of `small` on this CPU
  it is only sensible for batch work (`--file`) or when latency truly does not matter. For accuracy
  in live dictation, the cloud engine below is the better trade.
- **Hindi output script:** whisper writes Hindi in Devanagari, and mixed Hinglish comes out half
  Devanagari / half English. To get romanized Hinglish, set `language = "hi"` and an
  `initial_prompt` such as `"Transcribe Hindi in Latin script, e.g. 'mujhe kal office jana hai'."`
  (keep prompts out of `auto` mode — an English prompt pushes whisper to translate Hindi into English).
- **Auto language** is convenient but short clips can misdetect (e.g. Hindi → Urdu). If that happens,
  pin `language = "en"` or `"hi"`.
- The model stays resident after first use unless `unload_after_minutes` (or the dashboard toggle) is set.

## Cloud engine (optional, for accuracy)

Local whisper on a laptop CPU is the speed/accuracy compromise; if you want the accuracy of a large
whisper model without the wait, switch the engine to cloud. Any OpenAI-compatible transcription
endpoint works; Groq's free tier runs `whisper-large-v3-turbo`/`large-v3` very fast.

1. Get an API key (e.g. from Groq) and open Settings → Model → Engine → **Cloud**, paste the key.
2. Keep `whisper-large-v3` as the cloud model for the best accuracy, or `whisper-large-v3-turbo` for speed.
3. Test it without speaking: `grim.exe --file testdata\jfk.wav` uses whichever engine is configured.

**Privacy:** cloud mode uploads each clip to that provider. Local mode (the default) never does.
If the endpoint is unreachable the clip fails with a clear error and nothing is pasted.
The request is made with `curl.exe` (bundled with Windows), and the key is passed through stdin,
so it never appears on a command line.

## Known limitations

- Text cannot be injected into elevated windows (admin terminals) from a non-elevated process (UIPI).
- `paste` briefly replaces your clipboard and restores the previous **text** after ~200 ms; non-text
  clipboard contents (images/files) are not restored, and very slow apps may paste the old text.
  Use `method = "type"` if that matters.
- No autostart yet — start `grim.exe` yourself (it then lives in the tray; release builds have no
  console window).
- Cloud mode needs internet and sends audio to the provider; it is off unless you enable it.
- Cancel is available from the dashboard (Esc / the pill's ×) and the tray stop; there is no separate
  global cancel chord yet (a press shorter than 0.35 s is still dropped, as are silent clips).
- Toggle mode with silence detection (hands-free chunking) is Phase 5.
- The dashboard is a native desktop window only: no web frontend, no remote control.
- The real Copilot key + microphone path has not been exercised automatically (hooks ignore synthetic
  input); test it by hand once: run `grim.exe`, hold the Copilot key in Notepad, speak, release.

## Architecture

```
hotkey-hook thread (Win32 LL hook, message pump)      tray thread (tray-icon + msg pump)
        │ HotkeyEvent::{Pressed,Released}                     │ AppCommand::{OpenUi,Toggle,Quit}
        ▼                                                    ▼
main thread (orchestrator): owns cpal Recorder, mode state, config, history  ◄── AppCommand ── ui-manager thread
        │ Vec<f32> 16 kHz mono via crossbeam channel                              (eframe dashboard,
        ▼                                                                        created on demand)
asr-worker thread (below-normal priority): owns WhisperContext + WhisperState, loads lazily
        │ Result<Transcript> via crossbeam channel
        ▼
main thread: postprocess::clean → inject::deliver (paste / type) → history.jsonl
```

The executable embeds `assets/grim.ico` (plus product/version info) via `build.rs` + `winresource`,
so Explorer, the taskbar and Alt-Tab show the Grim mark. Regenerate the icon after changing the
brand drawing with `grim.exe --export-icon assets/grim.ico`.

Files: `src/main.rs` (orchestrator + CLI), `hotkey.rs` (hook + trigger parser), `audio.rs` (capture +
resample + RMS + WAV loading), `asr.rs` (whisper engine + worker), `inject.rs`, `postprocess.rs`,
`config.rs`, `history.rs` (JSONL history + stats), `foreground.rs` (active app name), `state.rs`
(shared state between orchestrator/tray/UI), `tray.rs`, `icon.rs` (drawn brand mark), and
`ui/` (`mod.rs` app + shell, `theme.rs` design tokens/widgets, `icons.rs` vector icons,
`dictation.rs`, `history.rs`, `settings.rs`, `rows.rs`). Scripts: `dev-env.ps1`, `fetch-model.ps1`,
`bench.ps1`, `capture-window.ps1` (dev screenshots), `fix-encoding.ps1` (keeps sources ASCII-only).

## Roadmap

- **Phase 0–1 (done):** working dictation loop (hook → record → whisper → paste), config, unit tests,
  `--file` replay benchmark with measured latency/memory baseline.
- **Phase 2 (mostly done) — hardening:** tray icon + menu (Open Grim, Start/stop, Quit), on-demand
  dashboard (Dictation/History/Settings), JSONL history + stats, `unload_after_minutes` honored,
  single instance, Esc cancel from the UI. Still open: start at login, audio cue (short beep on
  start/stop), elevate-at-logon option.
- **Phase 3 — hotkey polish:** `--sniff-keys` verification mode (done), cancel key, Caps Lock LED /
  beep feedback.
- **Phase 4 — quality:** vocabulary prompt presets, Hindi romanization post-step, more artifact
  filtering, regression fixtures from `wav_dir` clips, latency/RSS budget checks in CI.
- **Phase 5 — grim all day + speed:** hands-free mode with VAD chunking and streaming partials; evaluate
  faster engines (Moonshine, SenseVoice-small, streaming Zipformer via `sherpa-onnx`, or CTranslate2
  int8) because `small` whisper is too slow on this CPU for "instant" Hindi dictation. Also try
  `transcribe-cpp` (see below) for streaming Parakeet / Qwen3-ASR / Whisper turbo, optionally on Vulkan.
- **Phase 6 — Flow extras (opt-in):** selection rewrite/summarize via cloud API or an unloaded local
  LLM. Off by default because local LLMs cost gigabytes of RAM, which defeats the point of grim.


## Design budgets

| Metric | Target | Measured (release, base-q5_1 default) |
|---|---|---|
| Idle RSS (tray only, before any dictation) | < 15 MB | **11.8 MB** |
| Resident after first dictation | model + working set | ~260 MB peak |
| Idle CPU | ~0% | no polling, only the hook + channel waits |
| CPU while recording | <1% of one core | audio callback downmix only |
| Transcribe burst | 4 threads, below-normal priority | ~0.3× realtime (base), 0.14× (tiny) |
| Dashboard open | < 90 MB | **84.5 MB** working set (101 MB private) |
| After closing the dashboard | as low as the OS allows | **51 MB** working set (37 MB private): GPU driver and shared pages stay loaded in-process |
| Single-file portable exe | no external DLLs | one `grim.exe` + model file |

The dashboard is created on demand and destroyed on close, but Windows keeps the OpenGL
driver's DLL pages mapped in the process after first use, so the post-dashboard floor is higher
than a fresh start. A restarted grim is back to ~12 MB.
