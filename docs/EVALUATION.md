# Quantitative Evaluation

> **Scope:** Controlled end-to-end empirical benchmark of **Grim** (`dist\grim.exe --file`) measuring Word Error Rate (**WER**), Character Error Rate (**CER**), model load latency, ASR decode time, Real-Time Factor (**RTF**), and Peak Working Set (**Peak RSS**) across quantized Whisper configurations and CPU vs Vulkan GPU vs greedy decoding (`beam_size = 1`). All metrics below come directly from [`scripts/eval-metrics.ps1`](../scripts/eval-metrics.ps1), saved in [`docs/eval-results.json`](eval-results.json), plus `cargo test --locked`.

---

## 1. Testbed & Reference Corpus

- **Binary under test:** release build with `whisper-rs` + **Vulkan GPU** backend enabled (`cargo build --release --features gpu --locked`).
- **Execution flags per configuration:** `threads = 8`, `language = "en"`, `flash_attn = false`, `audio.denoise = false`, and post-processing toggles disabled (`remove_fillers = false`, `voice_commands = false`, `context_aware = false`) so raw ASR accuracy and latency are isolated cleanly.
- **Reference corpus (`testdata/`):** three `.wav` clips spanning clean historical speech (`jfk.wav`, `11.00s`), conversational filler-style speech (`tts-fillers.wav`, `9.93s`), and multi-clause trailing-word dictation (`tts-long.wav`, `17.54s`) to verify tail-truncation safety.
- **Accuracy normalization:** Case-insensitive alphanumeric token comparison for WER (Levenshtein edit distance over whitespace-normalized words) and whitespace-normalized lowercase edit distance for CER.
- **Real-Time Factor definition:** `RTF = (sum_decode_seconds) / (sum_audio_seconds)`, where decode time excludes cold model load (`total_transcribe_ms - model_load_ms`) to reflect steady-state resident daemon latency after first dictation. Values below `1.0` run faster than real time.

---

## 2. Multi-Model & CPU-vs-Vulkan-GPU Ablation

Measured via [`scripts/eval-metrics.ps1`](../scripts/eval-metrics.ps1) across all `6` configurations and `3` audio clips (`18` cold-process `--file` runs total):

| Configuration | WER (%) | CER (%) | Avg Load (ms) | Avg Decode (ms) | RTF | Peak RSS (MB) |
|---|---:|---:|---:|---:|---:|---:|
| `tiny-q5_1 (GPU, beam=5)` | `3.57` | `3.38` | `261` | `490` | `0.038` | `340.6` |
| `base-q5_1 (GPU, beam=5)` | `3.57` | `2.93` | `312` | `635` | `0.049` | `438.8` |
| `base-q8_0 (GPU, beam=5)` | `3.57` | `2.93` | `316` | `671` | `0.052` | `469.4` |
| `large-v3-turbo (CPU, beam=5)` | `3.57` | `3.15` | `441` | `17,413` | `1.358` | `1,037.8` |
| `large-v3-turbo (GPU, beam=5)` | `3.57` | `3.15` | `775` | `3,139` | `0.245` | `1,204.3` |
| `large-v3-turbo (GPU, beam=1)` (`fast_local`) | `3.57` | `3.15` | `678` | `2,440` | `0.190` | `1,122.2` |

### Key Analytical Takeaways

1. **Vulkan GPU speedup vs CPU (`large-v3-turbo-q5_0`):** Enabling `use_gpu = true` cuts average steady-state decode latency from **`17,413 ms`** (`RTF = 1.358`, slower than real time) down to **`3,139 ms`** (`RTF = 0.245`) — a **`5.55x` speedup**.
2. **Greedy decoding ablation (`fast_local`, `beam_size = 1`):** Dropping beam search width from `5` to `1` on GPU further lowers average decode time from **`3,139 ms` -> `2,440 ms`** (`RTF = 0.190`, **`7.14x` faster than CPU**) and trims Peak RSS from `1,204.3 MB` -> `1,122.2 MB`, with **zero accuracy regression** (`3.57%` WER, `3.15%` CER) on the reference set.
3. **Accuracy-memory Pareto frontier:** `tiny-q5_1` achieves `0.038` RTF (`490 ms` average decode) inside `340.6 MB` Peak RSS, while `base-q5_1` delivers `2.93%` CER at `0.049` RTF (`438.8 MB` Peak RSS), confirming why `base-q5_1` serves as the balanced low-footprint default and `large-v3-turbo` (`fast_local` / GPU) serves multilingual/heavy dictation.
4. **Daemon residency advantage:** In interactive tray mode, the Whisper context remains loaded in memory between dictations (until `unload_after_minutes`), amortizing the `261-775 ms` model load cost after the first utterance and keeping idle tray footprint around **~11.8 MB** (before first dictation).

---

## 3. Verification & Unit Test Suite

All deterministic audio DSP, chunking, voice-command parsing, HTTP API, MCP stdio server, and overlay rendering logic are covered by automated Rust tests:

```powershell
. .\scripts\dev-env.ps1
cargo test --locked
```

- **Result:** **`49 passed`**, `0 failed`, `0 ignored` (`0.06s`).
- Covered subsystems include:
  - Audio resampling (`48 kHz -> 16 kHz`), RMS silence trimming, stereo/loopback safe mixing, pause-aware chunk splitting (`audio::tests`).
  - Pure-Rust RNNoise (`nnnoiseless`) length preservation and speech energy retention (`audio::tests::denoise_16k_preserves_length_and_speech_energy`).
  - Immediate/delayed voice commands (`enter`, `send after X`), spoken links, inline self-corrections (`scratch that`, `wait no`), spoken lists, and meeting triggers (`postprocess::tests`).
  - MCP `initialize` / `tools/list` protocol handling (`mcp::tests`), local HTTP query clamping (`server::tests`), and floating overlay premultiplied-alpha / chime WAV invariants (`overlay::tests`).

---

## 4. Reproducibility

Re-run the multi-model benchmark from the repository root (outputs formatted summary to stdout and saves JSON to [`docs/eval-results.json`](eval-results.json)):

```powershell
.\scripts\eval-metrics.ps1
```
