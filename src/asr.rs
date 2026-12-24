//! whisper.cpp engine + a single dedicated worker thread that owns the model.
//!
//! Memory notes:
//! - Model weights are mmap'd by whisper.cpp, so only touched pages become RSS.
//! - One context and one reusable state per process; never transcribe in parallel.
//! - The worker runs at below-normal priority so dictation never fights the foreground app.
//! - The model can be swapped at runtime (`WorkerMsg::Configure`) and unloaded after idle time.

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
};

/// whisper.cpp logs every model detail to stderr by default; a dictation app should stay quiet.
fn quiet_whisper_logs() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        unsafe extern "C" fn noop(
            _level: u32,
            _text: *const std::os::raw::c_char,
            _user_data: *mut std::ffi::c_void,
        ) {
        }
        // SAFETY: `noop` never panics, never unwinds and ignores its arguments.
        unsafe { whisper_rs::set_log_callback(Some(noop), std::ptr::null_mut()) };
    });
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkerConfig {
    pub engine: crate::config::Engine,
    pub cloud: crate::config::CloudConfig,
    pub model_path: PathBuf,
    pub threads: usize,
    pub language: String,
    pub initial_prompt: String,
    pub flash_attn: bool,
    /// Run on the GPU when the build has a GPU backend and the machine has a device.
    pub use_gpu: bool,
    /// 1 = greedy, >1 = beam search.
    pub beam_size: usize,
    /// 0 = keep resident forever; >0 = drop the model after this many idle minutes.
    pub unload_after_minutes: u64,
    /// Optional external CLI command when `engine = "fast_local"`.
    pub fast_cmd: String,
}

/// "C:\...\models/ggml-base-q5_1.bin" -> "base-q5_1"
pub fn model_display_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    stem.strip_prefix("ggml-").unwrap_or(stem).to_string()
}

pub struct AsrJob {
    pub session_id: u64,
    pub seq: usize,
    pub audio_16k: Vec<f32>,
    pub speaker: Option<&'static str>,
    pub prompt_override: Option<String>,
}

pub struct WorkerResult {
    pub session_id: u64,
    pub outcome: std::result::Result<Transcript, String>,
}

pub struct Transcript {
    pub seq: usize,
    pub text: String,
    pub transcribe_ms: u64,
    /// Language whisper detected/used for this clip ("en", "hi", ...).
    pub language: String,
    pub speaker: Option<&'static str>,
}

pub struct AsrEngine {
    // Declaration order matters: `state` must drop before `ctx`.
    #[allow(dead_code)]
    ctx: WhisperContext,
    state: WhisperState,
    threads: i32,
    language: Option<String>,
    initial_prompt: Option<String>,
    beam_size: usize,
}

impl AsrEngine {
    pub fn load(cfg: &WorkerConfig) -> Result<Self> {
        let path_str = cfg
            .model_path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("model path is not valid UTF-8"))?;
        quiet_whisper_logs();
        let mut cparams = WhisperContextParameters::default();
        // Off by default: flash attention cuts idle RAM (~500 -> ~360 MB for small) but was ~1.8x
        // slower on CPU with quantized models on the test machine. Opt in via [model] flash_attn.
        cparams.flash_attn(cfg.flash_attn);
        // The Vulkan build auto-picks a GPU device; a CPU-only build ignores this.
        // Measured on the 680M: large-v3-turbo 8.8 s -> 3.1 s, small 2.4 s -> 4.6 s (cold).
        cparams.use_gpu(cfg.use_gpu);
        let ctx = WhisperContext::new_with_params(path_str, cparams)
            .with_context(|| format!("loading whisper model {}", cfg.model_path.display()))?;
        let state = ctx.create_state().context("creating whisper state")?;
        let language = {
            let l = cfg.language.trim();
            if l.is_empty() || l.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(l.to_string())
            }
        };
        let initial_prompt = if cfg.initial_prompt.trim().is_empty() {
            None
        } else {
            Some(cfg.initial_prompt.clone())
        };
        Ok(Self {
            ctx,
            state,
            threads: cfg.threads.clamp(1, 32) as i32,
            language,
            initial_prompt,
            beam_size: if cfg.engine == crate::config::Engine::FastLocal {
                1
            } else {
                cfg.beam_size.clamp(1, 8)
            },
        })
    }

    pub fn update_runtime(&mut self, cfg: &WorkerConfig) {
        self.threads = cfg.threads.clamp(1, 32) as i32;
        self.language = {
            let l = cfg.language.trim();
            if l.is_empty() || l.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(l.to_string())
            }
        };
        self.initial_prompt = if cfg.initial_prompt.trim().is_empty() {
            None
        } else {
            Some(cfg.initial_prompt.clone())
        };
        self.beam_size = if cfg.engine == crate::config::Engine::FastLocal {
            1
        } else {
            cfg.beam_size.clamp(1, 8)
        };
    }

    /// Transcribes 16 kHz mono f32 PCM. Returns the joined segment text (not yet cleaned) + language.
    pub fn transcribe(&mut self, audio_16k: &[f32]) -> Result<(String, String)> {
        self.transcribe_with_prompt(audio_16k, None)
    }

    /// Transcribes 16 kHz mono f32 PCM with an optional per-clip initial prompt override.
    pub fn transcribe_with_prompt(
        &mut self,
        audio_16k: &[f32],
        prompt_override: Option<&str>,
    ) -> Result<(String, String)> {
        let strategy = if self.beam_size > 1 {
            SamplingStrategy::BeamSearch {
                beam_size: self.beam_size as i32,
                patience: 1.0,
            }
        } else {
            SamplingStrategy::Greedy { best_of: 1 }
        };
        let mut params = FullParams::new(strategy);
        params.set_n_threads(self.threads);
        params.set_language(self.language.as_deref());
        params.set_translate(false);
        // Each clip is independent: no prompt bleed between dictations.
        params.set_no_context(true);
        // Short dictation clips are one segment; longer monologues are split by whisper as usual.
        params.set_single_segment(false);
        params.set_no_timestamps(true);
        params.set_suppress_blank(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(p) = prompt_override.map(str::trim).filter(|s| !s.is_empty()) {
            params.set_initial_prompt(p);
        } else if let Some(prompt) = &self.initial_prompt {
            params.set_initial_prompt(prompt);
        }
        // The encoder always runs a full 30 s window (1500 audio tokens), even for a
        // two-word dictation. For a single-window clip, cap the window to the clip
        // (+1 s margin) so short recordings don't pay for silence. Longer audio is
        // split into 30 s windows by whisper, so it keeps the default.
        if audio_16k.len() <= 30 * 16_000 {
            let secs = audio_16k.len() as f32 / 16_000.0;
            let audio_ctx = (((secs + 0.6).ceil() as i32) * 50).clamp(100, 1500);
            params.set_audio_ctx(audio_ctx);
        }

        self.state
            .full(params, audio_16k)
            .context("whisper transcription failed")?;

        let mut out = String::new();
        for i in 0..self.state.full_n_segments() {
            if let Some(seg) = self.state.get_segment(i) {
                let text = seg.to_str_lossy().unwrap_or_default();
                let text = text.trim();
                if !text.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(text);
                }
            }
        }
        let lang_id = self.state.full_lang_id_from_state();
        let language = whisper_rs::get_lang_str(lang_id).unwrap_or("").to_string();
        Ok((out, language))
    }
}

/// Spawns the ASR worker. The model loads lazily on the first job, can be swapped with
/// `WorkerMsg::Configure`, and is dropped after `unload_after_minutes` of idle time when set.
pub fn spawn_worker(
    initial: WorkerConfig,
    jobs: Receiver<AsrJob>,
    configs: Receiver<WorkerConfig>,
    results: Sender<WorkerResult>,
) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("asr-worker".into())
        .spawn(move || {
            #[cfg(windows)]
            // Normal priority prevents browsers/IDEs from starving GPU/CPU transcription dispatch.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
            }

            let mut cfg = initial;
            let mut engine: Option<AsrEngine> = None;
            let mut last_used = Instant::now();

            // Preload local whisper weights + compile GPU shaders right away so the first dictation is fast.
            let preload_local = cfg.unload_after_minutes == 0
                && (cfg.engine == crate::config::Engine::Local
                    || (cfg.engine == crate::config::Engine::FastLocal
                        && cfg.fast_cmd.trim().is_empty()))
                && cfg.model_path.exists();
            if preload_local {
                thread::sleep(Duration::from_millis(250));
                let t0 = Instant::now();
                if let Ok(mut eng) = AsrEngine::load(&cfg) {
                    if cfg.use_gpu {
                        let _ = eng.transcribe(&[0.0f32; 8000]);
                    }
                    eprintln!(
                        "[asr] preloaded {} in {:.0} ms",
                        cfg.model_path.display(),
                        t0.elapsed().as_secs_f64() * 1000.0
                    );
                    engine = Some(eng);
                }
            }

            loop {
                // Wait for a clip or a config change. When idle-unloading is enabled, wake up
                // every 15 s to check whether the model has been idle long enough; otherwise
                // the timer is effectively parked so an idle Grim does zero work.
                let idle_check = engine.is_some() && cfg.unload_after_minutes > 0;
                let tick = if idle_check {
                    Duration::from_secs(15)
                } else {
                    Duration::from_secs(86_400)
                };
                let job = crossbeam_channel::select! {
                    recv(configs) -> msg => {
                        let Ok(new_cfg) = msg else { break };
                        let model_changed = new_cfg.model_path != cfg.model_path
                            || new_cfg.flash_attn != cfg.flash_attn
                            || new_cfg.use_gpu != cfg.use_gpu
                            || new_cfg.engine != cfg.engine;
                        eprintln!(
                            "[asr] config: model={} lang={} threads={} flash_attn={} gpu={} beam={} unload_after={}m{}",
                            model_display_name(&new_cfg.model_path),
                            new_cfg.language,
                            new_cfg.threads,
                            new_cfg.flash_attn,
                            new_cfg.use_gpu,
                            new_cfg.beam_size,
                            new_cfg.unload_after_minutes,
                            if model_changed { " (model reload)" } else { "" }
                        );
                        cfg = new_cfg;
                        if model_changed {
                            engine = None;
                        } else if let Some(eng) = engine.as_mut() {
                            eng.update_runtime(&cfg);
                        }
                        // `continue` would need a label inside select!, so loop via a sentinel.
                        continue;
                    }
                    recv(jobs) -> msg => {
                        let Ok(job) = msg else { break };
                        job
                    }
                    recv(crossbeam_channel::after(tick)) -> _ => {
                        if idle_check {
                            let idle_for = last_used.elapsed();
                            if idle_for >= Duration::from_secs(cfg.unload_after_minutes * 60) {
                                engine = None;
                                eprintln!("[asr] unloaded model after {} min idle", idle_for.as_secs() / 60);
                            }
                        }
                        continue;
                    }
                };

                if job.audio_16k.is_empty() {
                    let _ = results.send(WorkerResult {
                        session_id: job.session_id,
                        outcome: Ok(Transcript {
                            seq: job.seq,
                            text: String::new(),
                            transcribe_ms: 0,
                            language: String::new(),
                            speaker: job.speaker,
                        }),
                    });
                    continue;
                }

                last_used = Instant::now();
                let use_external_fast = cfg.engine == crate::config::Engine::FastLocal
                    && !cfg.fast_cmd.trim().is_empty();
                let need_local_whisper = cfg.engine == crate::config::Engine::Local
                    || (cfg.engine == crate::config::Engine::FastLocal && !use_external_fast);
                if engine.is_none() && need_local_whisper {
                    let t0 = Instant::now();
                    match AsrEngine::load(&cfg) {
                        Ok(e) => {
                            eprintln!(
                                "[asr] loaded {} in {:.0} ms",
                                cfg.model_path.display(),
                                t0.elapsed().as_secs_f64() * 1000.0
                            );
                            engine = Some(e);
                        }
                        Err(e) => {
                            let _ = results.send(WorkerResult {
                                session_id: job.session_id,
                                outcome: Err(format!("{e:#}")),
                            });
                            continue;
                        }
                    }
                }
                let t0 = Instant::now();
                let audio_secs = job.audio_16k.len() as f64 / 16_000.0;
                let outcome = if cfg.engine == crate::config::Engine::Cloud {
                    crate::cloud::transcribe(&job.audio_16k, &cfg.cloud, &cfg.language)
                } else if use_external_fast {
                    transcribe_fast_cmd(&job.audio_16k, &cfg.fast_cmd)
                } else {
                    match engine.as_mut() {
                        Some(eng) => eng.transcribe_with_prompt(
                            &job.audio_16k,
                            job.prompt_override.as_deref(),
                        ),
                        None => continue,
                    }
                };
                match outcome {
                    Ok((text, language)) => {
                        let ms = t0.elapsed().as_millis() as u64;
                        eprintln!(
                            "[asr] s={}#{} {:.1}s audio -> {} ms ({:.2}x realtime) lang={}",
                            job.session_id,
                            job.seq,
                            audio_secs,
                            ms,
                            (ms as f64 / 1000.0) / audio_secs.max(0.001),
                            language
                        );
                        let _ = results.send(WorkerResult {
                            session_id: job.session_id,
                            outcome: Ok(Transcript {
                                seq: job.seq,
                                text,
                                transcribe_ms: ms,
                                language,
                                speaker: job.speaker,
                            }),
                        });
                    }
                    Err(e) => {
                        let _ = results.send(WorkerResult {
                            session_id: job.session_id,
                            outcome: Err(format!("{e:#}")),
                        });
                    }
                }
                last_used = Instant::now();
            }
        })
        .expect("failed to spawn asr worker")
}

/// Runs an external fast local CLI engine (e.g. `sherpa-onnx-offline` / Parakeet / SenseVoice)
/// over a temporary 16 kHz mono WAV file and captures stdout.
pub fn transcribe_fast_cmd(audio_16k: &[f32], cmd_template: &str) -> Result<(String, String)> {
    let wav_path = std::env::temp_dir().join(format!("grim-fast-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: crate::audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut w = hound::WavWriter::create(&wav_path, spec)?;
        for &s in audio_16k {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()?;
    }

    let wav_str = wav_path.to_string_lossy().into_owned();
    let parts: Vec<String> = cmd_template
        .split_whitespace()
        .map(|tok| tok.replace("{wav}", &wav_str))
        .collect();
    if parts.is_empty() {
        let _ = std::fs::remove_file(&wav_path);
        anyhow::bail!("[model] fast_cmd is empty");
    }
    let mut cmd = std::process::Command::new(&parts[0]);
    for arg in &parts[1..] {
        cmd.arg(arg);
    }
    if !cmd_template.contains("{wav}") {
        cmd.arg(&wav_path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output();
    let _ = std::fs::remove_file(&wav_path);
    let out = out.with_context(|| format!("running fast_cmd '{}'", parts[0]))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("fast_cmd failed: {}", err.trim());
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((txt, String::new()))
}
