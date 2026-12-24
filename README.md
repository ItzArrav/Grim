# Grim — low-memory GPU dictation for Windows & Linux

Hold a key, talk (English, Hindi, Hinglish, or 90+ Whisper languages), release, and polished text lands cleanly in whatever app has focus.
Local-first (`whisper.cpp`, CPU + Vulkan GPU), no Electron/WebView, no heavy local LLM, no telemetry. Built to idle around ~12 MB RAM in the tray while beating cloud dictation tools on responsiveness and privacy.

<p align="center">
  <img src="docs/screenshots/dashboard-ready.jpg" alt="Grim Dictation Dashboard (Ready)" width="49%" />
  <img src="docs/screenshots/dashboard-listening.jpg" alt="Grim Dictation Dashboard (Listening Live)" width="49%" />
</p>

## Download & Install

### Windows
**[Download Grim for Windows](https://github.com/ItzArrav/Grim/raw/main/dist/grim.exe)** - single `.exe`, no install. Just run it.

The binary is committed at [dist/grim.exe](dist/grim.exe), so the link always serves the latest GPU-enabled (`whisper-rs/vulkan`) build. Put it in a folder you own (next to `grim.toml` and a `models` folder), or just run it and download models from the Models page.

### Linux (Linux Mint XFCE, Ubuntu, Fedora)
Run the unified setup script (installs `apt` / `dnf` dependencies, configures `/dev/input/event*` `input` group for global X11 & Wayland hotkeys, downloads the default model, and builds with Vulkan GPU when `glslc` is available):

```bash
git clone https://github.com/ItzArrav/Grim.git
cd Grim
chmod +x scripts/install-linux.sh
./scripts/install-linux.sh
```

- **Linux Mint XFCE (X11):** uses `evdev` hotkeys + `xdotool` / `xclip` + PipeWire/Pulse monitor loopback + `.desktop` autostart cleanly.
- **Ubuntu & Fedora (Wayland / X11):** uses `evdev` hotkeys + `ydotool`/`wtype`/`wl-clipboard` (Wayland) or `xdotool` (X11) + StatusNotifier (`ksni`) tray. On Wayland, run `systemctl --user enable --now ydotool` (or start `ydotoold`) for typing/Enter injection, and log out/in once after joining the `input` group.

## What it does today

- **Global hotkey (`WH_KEYBOARD_LL`) + `Paste Last` picker (`Ctrl+Alt+V`)**: push-to-talk or toggle mode, Copilot key (`F23` / `Win+Shift+F23` / scan code `0x6E`) supported out of the box, plus `Ctrl+Alt+V` (`paste_last`) to pick & paste any recent dictation back into your previous window.
- **Vulkan GPU acceleration, `Fast` engine & live partial words**: long dictations transcribe at pauses in the background (~8-14 s chunks) and stream completed words live right inside the floating pill (`large-v3-turbo-q5_0` stays crisp). Pick `fast_local` in Settings for greedy Whisper (`beam_size = 1`) or hook up an external fast CLI (`sherpa-onnx-offline`, Parakeet, SenseVoice via `[model] fast_cmd`).
- **Voice commands & inline editing (100% local)**:
  - **Immediate / delayed send & web search**: say `"enter"`, `"send"`, `"send it"`, `"send after 30 seconds"`, or `"search google/perplexity for ..."` to deliver+enter, count down safely in the tray, or launch a browser search.
  - **Command Mode on highlighted text (with Cloud AI polish)**: highlight text in any app and say `"make this concise"`, `"make it formal"`, `"fix grammar"`, `"turn this into bullets"`, `"summarize this"`, or `"translate to Spanish"`, or generate drafts via `"write a ..."`.
  - **Edit & selection commands**: `"undo that"`, `"delete that"`, `"scratch that"`, `"select all"`, `"copy that"`, `"cut that"`, `"paste that"`.
  - **Mid-sentence self-corrections & formatting**: `"scratch that"`, `"wait no"`, `"actually no"`, `"or rather"`, `"no wait"` replace the preceding slip cleanly; `"new line"` / `"new paragraph"` insert breaks; `"first ... second ... third ..."`, `"number one ... number two ..."`, and `"bullet ... bullet ..."` format into multi-line lists.
  - **Spoken links & loop deduplication**: converts `"github dot com"` / `"https colon slash slash ..."` into clean URLs and collapses Whisper repetition loops or doubled tail clauses.
- **Zero-LLM Browser & IDE Project Context**: detects web apps from browser window titles (`Gmail`, `GitHub`, `WhatsApp`, `YouTube`, `Slack`, `Notion`, etc.) so per-app styles match per-website, and reads recent filenames from your focused IDE workspace (`workspace_dirs`) to bias Whisper prompts accurately on code identifiers.
- **Dual-Speaker Meeting Notetaker (`You` vs `Remote`) + Voice Trigger + Auto-Detection**: click Copilot and say `"meeting is on"` (or `"start meeting"` / `"record meeting"`) to start hands-free recording with microphone + WASAPI / PipeWire loopback separation (`**You:**` and `**Remote:**` in `notes/meeting-YYYY-MM-DD-HHMM.md`). Grim detects Zoom, Google Meet, Microsoft Teams, Slack Huddles, Discord Voice, Cisco Webex, Jitsi, Skype, Whereby, BlueJeans, GoTo, and Chime automatically.
- **Built-in MCP Server (`grim mcp`), Multi-Format Media Transcriber & CLI Control**: connect coding agents via `{ "command": "grim", "args": ["mcp"] }` for `list_meetings`, `search_transcripts`, `get_transcript`, and `search_history`; transcribe WAV/MP3/M4A/MP4/OGG/FLAC/MKV/WEBM via `grim transcribe <media>`; control the tray app via `grim status|toggle|meeting|cancel|history|notes`.
- **Pure-Rust RNNoise denoiser (`audio.denoise = true`)**: suppresses laptop fan/room hiss cleanly via `nnnoiseless` before transcription, boosting Whisper mode clarity.
- **Local HTTP API (`127.0.0.1:7865`) & Linux/Windows CI releases**: `/status`, `/history`, `/notes?q=...`, `/toggle`, `/meeting`, `/cancel`; tagged releases build `.deb`, `.rpm`, `.tar.gz`, and `grim.exe` via GitHub Actions.
- **Optional Cloud engine & AI text polish (off by default)**: any OpenAI-compatible transcription (`/audio/transcriptions`) or chat (`/chat/completions`, Groq by default) endpoint for spoken rewrites (`"rewrite formally..."`, `"make this a bullet list..."`) and automatic meeting summaries — zero extra local RAM.
- **OS startup**: toggle **Launch at login** (`HKCU\...\Run\Grim` on Windows, `~/.config/autostart/grim.desktop` on Linux) to start silently in the background tray without opening a window.
- **Floating ambient pill & sound cues**: click-through Win32 layered bottom pill (`WS_EX_NOACTIVATE`) with live reactive waveform bars, soft edge aura, and gentle start/stop audio chimes (0% CPU and hidden when idle; toggleable in Settings).
- **Tray mic indication & single instance**: orange dot while listening, blue while transcribing/counting down, plus on-demand native `egui`/`eframe` dashboard (`Dictation`, `History`, `Models`, `Settings`).

## Quick start

```powershell
. .\scripts\dev-env.ps1              # adds Rust, MinGW gcc, LLVM/libclang, CMake to PATH (this shell only)
.\scripts\fetch-model.ps1            # downloads ggml-base-q5_1.bin (default; Large V3 Turbo also available in Models)
cargo test
cargo build --release --features gpu # includes whisper.cpp Vulkan GPU backend (fallback to CPU is automatic)
.\target\release\grim.exe            # tray app: creates grim.toml on first run, then listens silently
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
autostart = false          # launch silently in tray on Windows sign-in (HKCU\...\Run\Grim)
overlay = true             # floating bottom waveform pill + soft edge aura while listening

[hotkey]
trigger = "copilot"        # copilot | right_ctrl | capslock | f13..f24 | pause | any combo e.g. "ctrl+alt+space"
mode = "push_to_talk"      # push_to_talk (hold) | toggle (press to start, press again to stop)
paste_last = "ctrl+alt+v"  # global shortcut to pick & paste from history back into your previous app

[model]
engine = "local"           # local (whisper.cpp) | fast_local (greedy / fast_cmd) | cloud (see [cloud])
path = "models/ggml-base-q5_1.bin"
fast_cmd = ""              # optional CLI for fast_local, e.g. "sherpa-onnx-offline ... {wav}"
language = "auto"          # auto | en | hi
threads = 4                # 4 is a good default on laptops; 8 can help CPU-only runs
unload_after_minutes = 0   # 0 = keep resident; >0 unloads the model after N idle minutes
flash_attn = false         # off by default (slower on Vulkan GPU builds)
use_gpu = true             # use Vulkan GPU when built with `--features gpu` (falls back to CPU)
beam_size = 5              # 5 protects accuracy and resists repetition loops

[server]
port = 7865                # loopback 127.0.0.1 HTTP API (0 disables; powers `grim status/toggle/meeting`)

[cloud]                    # only used when engine = "cloud" or text.ai_polish = true
url = "https://api.groq.com/openai/v1/audio/transcriptions"
model = "whisper-large-v3-turbo"
api_key = ""               # Groq or OpenAI key; stored in grim.toml, editable in Settings
chat_url = "https://api.groq.com/openai/v1/chat/completions"
chat_model = "llama-3.3-70b-versatile"

[output]
method = "paste"           # paste (clipboard + Ctrl+V) | type (SendInput unicode)
restore_clipboard = true

[audio]
device = ""                # substring of mic name; empty = system default (see --list-devices)
max_seconds = 120
wav_dir = ""               # e.g. "clips" to dump every recording as 16 kHz WAV
sound_cue = true           # subtle soft chime when dictation starts and stops
whisper_mode = false       # boost quiet whispering audio and lower silence threshold
denoise = false            # opt-in pure-Rust RNNoise denoiser (use for noisy rooms/raw mics)

[text]
initial_prompt = ""        # leave empty for auto language (see Hindi notes)
dictionary = []            # e.g. ["Wispr Flow", "AyuGram", "Vulkan"] (biased into prompt)
snippets = []              # e.g. [["my email", "you@example.com"]]
replacements = []          # e.g. [["whisper flow", "Wispr Flow"]]
styles = []                # e.g. [["Chat", "casual, lowercase"], ["Gmail", "warm formal email"]]
hinglish_latin = false     # true = write Hindi/Hinglish in Latin script instead of Devanagari
workspace_dirs = []        # extra project directories whose filenames bias Whisper in IDEs
remove_fillers = true      # drop "um", "uh", "hmm", "ah", ... (English + Hindi)
fillers = []               # extra whole words to drop, e.g. ["basically", "matlab"]
voice_commands = true      # "enter", "send after X", edit shortcuts, inline edits, spoken lists
context_aware = true       # strip trailing period in terminals / short chat messages
ai_polish = false          # optional Cloud LLM cleanup / "rewrite ..." commands (off by default)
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
- Cloud transcription and optional Cloud AI polish require internet and an API key; both are off by default.
- **Android mobile companion:** Android builds are not yet implemented.
- **Linux desktop notes:** compiled/tested targets should run `scripts/install-linux.sh` (Mint XFCE uses `xdotool` + `xclip`; Wayland on Ubuntu/Fedora needs `ydotoold` or `wtype` + `wl-clipboard`, and non-exclusive `evdev` hotkeys require membership in the `input` group). The transparent floating pill overlay is currently Windows-only (`overlay.rs` still plays PipeWire/Pulse audio chimes cleanly on Linux).
- Cancel is available from the dashboard (Esc / the pill's ×) and the tray stop; a press shorter than 0.35 s or silence-only audio is ignored.
- The dashboard is a native desktop window only: no WebView or web backend.

## Architecture

```
hotkey-hook thread (Win32 LL hook, message pump)      tray thread (tray-icon + msg pump)
        │ HotkeyEvent::{Pressed,Released}                     │ AppCommand::{OpenUi,Toggle,ToggleMeeting,Quit}
        ▼                                                    ▼
main thread (orchestrator): cpal mic (+ WASAPI loopback), chunk splitter, delayed sends ◄── ui-manager thread
        │ 16 kHz mono audio chunks via crossbeam channel                                     (eframe dashboard,
        ▼                                                                                     created on demand)
asr-worker thread (below-normal priority): WhisperContext (CPU / Vulkan GPU) or cloud upload
        │ Result<Transcript> via crossbeam channel
        ▼
main thread: postprocess::clean (fillers, loops, links, edits, lists, snippets)
             → parse_command → [optional cloud::polish_text] → apply_context → inject::deliver / notes/
```

The executable embeds `assets/grim.ico` (plus product/version info) via `build.rs` + `winresource`,
so Explorer, the taskbar and Alt-Tab show the Grim mark. Regenerate the icon after changing the
brand drawing with `grim.exe --export-icon assets/grim.ico`.

Files: `src/main.rs` (orchestrator + CLI), `hotkey.rs` (hook + trigger parser), `audio.rs` (mic + WASAPI loopback + resample + chunk splitter), `asr.rs` (whisper engine + worker), `cloud.rs` (optional cloud STT & AI text polish), `inject.rs`, `postprocess.rs`, `notes.rs` (meeting notes Markdown writer), `autostart.rs` (Windows Run key), `config.rs`, `history.rs`, `foreground.rs`, `state.rs`, `tray.rs`, `icon.rs`, and `ui/` (`mod.rs`, `theme.rs`, `icons.rs`, `dictation.rs`, `history.rs`, `settings.rs`, `rows.rs`).

## Roadmap

- **Windows, Linux desktop & Flow parity (done):** immediate/delayed Enter, web search, highlighted-text Command Mode, edit shortcuts, spoken links, loop/clause dedup, inline corrections & spoken lists, per-app writing styles, Whisper mode, Dictionary/Snippets/Replacements UI, Meeting Notetaker + loopback, autostart, floating pill + chimes, optional Cloud AI polish & summaries, and Linux (`evdev` + `xdotool`/`ydotool` + PipeWire) port.
- **Next:** Linux floating pill window (`layer-shell` / X11 overlay) and Android companion (IME + Accessibility / MediaProjection loopback).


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

## Quantitative Evaluation

Controlled benchmark across `6` quantized Whisper / backend configurations (`3` clips, `18` release runs via [`scripts/eval-metrics.ps1`](scripts/eval-metrics.ps1); full methodology and ablation analysis in [`docs/EVALUATION.md`](docs/EVALUATION.md)):

| Configuration | WER (%) | CER (%) | Avg Load (ms) | Avg Decode (ms) | RTF | Peak RSS (MB) |
|---|---:|---:|---:|---:|---:|---:|
| `tiny-q5_1 (GPU, beam=5)` | `3.57` | `3.38` | `261` | `490` | `0.038` | `340.6` |
| `base-q5_1 (GPU, beam=5)` | `3.57` | `2.93` | `312` | `635` | `0.049` | `438.8` |
| `base-q8_0 (GPU, beam=5)` | `3.57` | `2.93` | `316` | `671` | `0.052` | `469.4` |
| `large-v3-turbo (CPU, beam=5)` | `3.57` | `3.15` | `441` | `17,413` | `1.358` | `1,037.8` |
| `large-v3-turbo (GPU, beam=5)` | `3.57` | `3.15` | `775` | `3,139` | `0.245` | `1,204.3` |
| `large-v3-turbo (GPU, beam=1)` (`fast_local`) | `3.57` | `3.15` | `678` | `2,440` | `0.190` | `1,122.2` |

- **Vulkan GPU + greedy speedup:** `use_gpu = true` improves `large-v3-turbo` decode speed **`5.55x`** (`17,413 ms -> 3,139 ms`), and `fast_local` (`beam = 1`) reaches **`7.14x`** (`2,440 ms`, `RTF = 0.190`) with identical WER/CER on the reference corpus.
- **Automated unit test suite:** `cargo test --locked` -> **`49 passed`**, `0 failed`, `0 ignored`.
