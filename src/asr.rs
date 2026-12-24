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
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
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
            beam_size: cfg.beam_size.clamp(1, 8),
        })
    }

    /// Transcribes 16 kHz mono f32 PCM. Returns the joined segment text (not yet cleaned) + language.
    pub fn transcribe(&mut self, audio_16k: &[f32]) -> Result<(String, String)> {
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
        if let Some(prompt) = &self.initial_prompt {
            params.set_initial_prompt(prompt);
        }
        // The encoder always runs a full 30 s window (1500 audio tokens), even for a
        // two-word dictation. For a single-window clip, cap the window to the clip
        // (+1 s margin) so short recordings don't pay for silence. Longer audio is
        // split into 30 s windows by whisper, so it keeps the default.
        if audio_16k.len() <= 30 * 16_000 {
            let secs = audio_16k.len() as f32 / 16_000.0;
            let audio_ctx = (((secs.ceil() as i32) + 1) * 50).min(1500);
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
            // SAFETY: GetCurrentThread pseudo-handle is always valid for the calling thread.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            #[cfg(target_os = "linux")]
            unsafe {
                let _ = libc::nice(10);
            }

            let mut cfg = initial;
            let mut engine: Option<AsrEngine> = None;
            let mut last_used = Instant::now();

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
                        }),
                    });
                    continue;
                }

                last_used = Instant::now();
                // Cloud mode never loads the local model (keeps memory at the tray baseline).
                if engine.is_none() && cfg.engine == crate::config::Engine::Local {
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
                } else {
                    match engine.as_mut() {
                        Some(eng) => eng.transcribe(&job.audio_16k),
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
