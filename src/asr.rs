//! Unified `transcribe.cpp` (`ggml` + Vulkan GPU) engine and single dedicated ASR worker.
//!
//! Supports:
//! - **Parakeet Unified English** (`parakeet-unified-en-0.6b-Q8_0.gguf` / `Q5_K_M`): cache/windowed
//!   live streaming while holding the hotkey (~160-560ms partials, native punctuation & capitalization,
//!   400ms trailing silence padding, and RNN-T vocabulary bias), plus offline batch decoding.
//! - **Whisper** (`.bin` and `.gguf`): pause-chunked or offline batch decoding for Hindi, Hinglish,
//!   and 99 languages.
//!
//! Memory & latency notes:
//! - Weights are mmap'd into CPU/GPU memory once and kept resident until `unload_after_minutes`.
//! - When running on Vulkan GPU (`DeviceType::Gpu` / `DeviceType::Igpu`), `n_threads = 1` prevents
//!   spinning CPU workers from contending with the lightweight per-token decoder.

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::thread;
use std::time::{Duration, Instant};
use transcribe_cpp::{
    Backend, DeviceType, ExtSlot, Feature, Model, ModelOptions, ParakeetVocabularyOptions,
    RunExtension, RunOptions, Session, SessionOptions, StreamOptions, TimestampKind,
    WhisperRunOptions,
};

#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
};

/// 400 ms trailing silence at 16 kHz for offline Parakeet runs.
const UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES: usize = 6_400;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Creates a unique, non-predictable file in the OS temp directory using `create_new(true)`
/// (and mode `0o600` on Unix) so audio/JSON IPC files cannot be pre-planted or hijacked.
pub fn create_private_temp_file(prefix: &str, ext: &str) -> Result<(std::fs::File, PathBuf)> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let dir = std::env::temp_dir();
    for _ in 0..16 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("{prefix}-{pid}-{nanos:x}-{seq}.{ext}"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(e).with_context(|| format!("creating private temp file {}", path.display()))
            }
        }
    }
    anyhow::bail!("could not allocate unique temp file under {}", dir.display());
}
const STREAM_PREWARM_SAMPLES: usize = 24_000;

static QUIET_LOGS: Once = Once::new();

fn init_quiet_logs() {
    QUIET_LOGS.call_once(|| {
        transcribe_cpp::disable_logging();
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
    pub dictionary: Vec<String>,
    pub replacements: Vec<(String, String)>,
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

/// `"C:\...\models/parakeet-unified-en-0.6b-Q8_0.gguf"` -> `"parakeet-unified-en-0.6b-Q8_0"`
pub fn model_display_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    stem.strip_prefix("ggml-").unwrap_or(stem).to_string()
}

/// True if the model filename identifies a streaming-capable Parakeet model.
#[cfg(test)]
pub fn model_supports_streaming(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase().starts_with("parakeet"))
        .unwrap_or(false)
}

pub struct AsrJob {
    pub session_id: u64,
    pub seq: usize,
    pub audio_16k: Vec<f32>,
    pub speaker: Option<&'static str>,
    pub prompt_override: Option<String>,
}

pub enum AsrMsg {
    OneShot(AsrJob),
    StreamBegin {
        session_id: u64,
    },
    StreamChunk {
        session_id: u64,
        audio_16k: Vec<f32>,
    },
    StreamFinish {
        session_id: u64,
        tail_16k: Vec<f32>,
        prompt_override: Option<String>,
    },
    StreamCancel {
        session_id: u64,
    },
}

pub enum WorkerResult {
    Partial {
        session_id: u64,
        text: String,
    },
    Complete {
        session_id: u64,
        outcome: std::result::Result<Transcript, String>,
    },
}

pub struct Transcript {
    pub seq: usize,
    pub text: String,
    pub transcribe_ms: u64,
    /// Language detected or configured for this clip ("en", "hi", ...).
    pub language: String,
    pub speaker: Option<&'static str>,
}

pub struct AsrEngine {
    model: Model,
    session: Session,
    arch: String,
    supports_streaming: bool,
    accepts_parakeet_vocab: bool,
    accepts_whisper_ext: bool,
    supports_context_prompt: bool,
    supports_lang_hint: bool,
    supports_lang_detect: bool,
    default_lang: Option<String>,
    language: Option<String>,
    initial_prompt: Option<String>,
    dictionary: Vec<String>,
    replacements: Vec<(String, String)>,
    is_gpu: bool,
}

impl AsrEngine {
    pub fn load(cfg: &WorkerConfig) -> Result<Self> {
        init_quiet_logs();
        let backend = if cfg.use_gpu && transcribe_cpp::backend_available(Backend::Vulkan) {
            Backend::Auto
        } else {
            Backend::Cpu
        };
        let model_opts = ModelOptions {
            backend,
            ..Default::default()
        };
        let model = Model::load_with(&cfg.model_path, &model_opts)
            .with_context(|| format!("loading ASR model {}", cfg.model_path.display()))?;

        let device_type = model
            .device()
            .map(|d| d.device_type)
            .unwrap_or(DeviceType::Cpu);
        let is_gpu = matches!(device_type, DeviceType::Gpu | DeviceType::Igpu);
        if cfg.use_gpu && !is_gpu {
            eprintln!(
                "[asr] GPU requested but running on CPU ({}); live streaming disabled",
                model.backend()
            );
        }
        let threads = if is_gpu {
            1
        } else {
            cfg.threads.clamp(1, 32) as i32
        };

        let session = model
            .session_with(&SessionOptions {
                n_threads: threads,
                ..Default::default()
            })
            .context("creating transcribe.cpp session")?;

        let arch = model.arch();
        let caps = match model.capabilities() {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("[asr] reading model capabilities failed: {e:#}");
                None
            }
        };
        let supports_streaming = caps.as_ref().map(|c| c.supports_streaming).unwrap_or(false)
            && is_gpu;
        let supports_lang_detect = caps
            .as_ref()
            .map(|c| c.supports_language_detect)
            .unwrap_or(false);
        let supports_lang_hint = caps
            .as_ref()
            .map(|c| c.supports_language_detect || c.languages.len() > 1)
            .unwrap_or(arch != "parakeet");
        let default_lang = caps
            .as_ref()
            .and_then(|c| c.languages.first().cloned())
            .or_else(|| (arch == "parakeet").then(|| "en".to_string()));
        let accepts_parakeet_vocab = arch == "parakeet"
            && model.accepts_ext(
                ExtSlot::Run,
                transcribe_cpp::sys::TRANSCRIBE_EXT_KIND_PARAKEET_VOCABULARY,
            );
        let accepts_whisper_ext = model.supports(Feature::InitialPrompt);
        let supports_context_prompt = model.supports(Feature::ContextPrompt);

        let mut engine = Self {
            model,
            session,
            arch,
            supports_streaming,
            accepts_parakeet_vocab,
            accepts_whisper_ext,
            supports_context_prompt,
            supports_lang_hint,
            supports_lang_detect,
            default_lang,
            language: None,
            initial_prompt: None,
            dictionary: Vec::new(),
            replacements: Vec::new(),
            is_gpu,
        };
        engine.update_runtime(cfg);
        Ok(engine)
    }

    pub fn supports_streaming(&self) -> bool {
        self.supports_streaming
    }

    pub fn backend_label(&self) -> String {
        self.model.backend()
    }

    pub fn update_runtime(&mut self, cfg: &WorkerConfig) {
        let lang_raw = cfg.language.trim();
        self.language = if !self.supports_lang_hint {
            None
        } else if lang_raw.is_empty() || lang_raw.eq_ignore_ascii_case("auto") {
            if self.supports_lang_detect {
                None
            } else {
                self.default_lang.clone()
            }
        } else {
            Some(lang_raw.to_string())
        };
        self.initial_prompt = if cfg.initial_prompt.trim().is_empty() {
            None
        } else {
            Some(cfg.initial_prompt.clone())
        };
        self.dictionary = cfg
            .dictionary
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.replacements = cfg
            .replacements
            .iter()
            .filter_map(|(from, to)| {
                let f = from.trim();
                let t = to.trim();
                (!f.is_empty() && !t.is_empty()).then(|| (f.to_string(), t.to_string()))
            })
            .collect();
    }

    fn build_run_options(&self, prompt_override: Option<&str>, for_stream: bool) -> RunOptions {
        let mut opts = RunOptions {
            timestamps: TimestampKind::None,
            language: self.language.clone(),
            ..Default::default()
        };

        let effective_prompt = prompt_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.initial_prompt.clone());

        if self.accepts_parakeet_vocab
            && (!self.dictionary.is_empty() || !self.replacements.is_empty())
        {
            let (vocab, sounds_like) =
                build_parakeet_vocab(&self.dictionary, &self.replacements);
            opts.vocabulary = vocab;
            opts.family = Some(RunExtension::ParakeetVocabulary(
                ParakeetVocabularyOptions {
                    // Use the model's family default boost (-1 / None) matching Hex "normal",
                    // and attach replacement mishearings as declared `sounds_like` spellings.
                    boost: None,
                    sounds_like,
                    ..Default::default()
                },
            ));
        } else if !for_stream {
            if self.accepts_whisper_ext {
                if let Some(p) = effective_prompt {
                    opts.family = Some(RunExtension::Whisper(WhisperRunOptions {
                        initial_prompt: Some(p),
                        condition_on_prev_tokens: Some(false),
                        ..Default::default()
                    }));
                } else {
                    opts.family = Some(RunExtension::Whisper(WhisperRunOptions {
                        condition_on_prev_tokens: Some(false),
                        ..Default::default()
                    }));
                }
            } else if self.supports_context_prompt {
                opts.prompt = effective_prompt;
            }
        }
        opts
    }

    fn pad_for_model<'a>(&self, pcm: &'a [f32]) -> std::borrow::Cow<'a, [f32]> {
        if self.arch == "parakeet" && !pcm.is_empty() {
            let mut v = Vec::with_capacity(pcm.len() + UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES);
            v.extend_from_slice(pcm);
            v.resize(pcm.len() + UNIFIED_ENGLISH_TRAILING_SILENCE_SAMPLES, 0.0);
            std::borrow::Cow::Owned(v)
        } else {
            std::borrow::Cow::Borrowed(pcm)
        }
    }

    /// Transcribes 16 kHz mono f32 PCM. Returns the decoded text + detected/configured language.
    pub fn transcribe(&mut self, audio_16k: &[f32]) -> Result<(String, String)> {
        self.transcribe_with_prompt(audio_16k, None)
    }

    /// Transcribes 16 kHz mono f32 PCM with an optional per-clip initial prompt override.
    pub fn transcribe_with_prompt(
        &mut self,
        audio_16k: &[f32],
        prompt_override: Option<&str>,
    ) -> Result<(String, String)> {
        let padded = self.pad_for_model(audio_16k);
        let opts = self.build_run_options(prompt_override, false);
        let tr = self
            .session
            .run(&padded, &opts)
            .context("transcribe.cpp inference failed")?;
        let text = tr.text.trim().to_string();
        let lang = tr
            .language
            .or_else(|| self.language.clone())
            .or_else(|| self.default_lang.clone())
            .unwrap_or_default();
        Ok((text, lang))
    }

    fn prewarm(&mut self) {
        let silence = vec![0.0f32; STREAM_PREWARM_SAMPLES];
        if let Err(e) = self.session.run(&silence, &RunOptions::default()) {
            eprintln!("[asr] GPU run prewarm skipped: {e:#}");
        }
        if self.supports_streaming {
            match self.open_stream() {
                Ok(mut s) => {
                    let _ = s.feed(&silence[..8_000]);
                    let _ = s.finalize();
                }
                Err(e) => eprintln!("[asr] GPU stream prewarm skipped: {e:#}"),
            }
        }
    }

    fn open_stream(&mut self) -> Result<transcribe_cpp::Stream<'_>> {
        let run_opts = self.build_run_options(None, true);
        // Use model defaults (L=5.6s / C=1.04s / R=1.04s for parakeet-unified-en) for highest accuracy.
        Ok(self.session.stream(&run_opts, &StreamOptions::default())?)
    }
}

fn build_parakeet_vocab(
    dictionary: &[String],
    replacements: &[(String, String)],
) -> (Vec<String>, Vec<(usize, String)>) {
    let mut vocab: Vec<String> = Vec::new();
    let mut sounds_like: Vec<(usize, String)> = Vec::new();

    for word in dictionary {
        let w = word.trim();
        if !w.is_empty() && !vocab.iter().any(|existing| existing == w) {
            vocab.push(w.to_string());
        }
    }
    for (from, to) in replacements {
        let from_t = from.trim();
        let to_t = to.trim();
        if to_t.is_empty() {
            continue;
        }
        let idx = if let Some(pos) = vocab.iter().position(|v| v == to_t) {
            pos
        } else {
            vocab.push(to_t.to_string());
            vocab.len() - 1
        };
        if from_t.chars().count() >= 2 {
            sounds_like.push((idx, from_t.to_string()));
        }
    }
    (vocab, sounds_like)
}

fn update_streaming_flag(flag: &Option<Arc<AtomicBool>>, engine: Option<&AsrEngine>) {
    if let Some(f) = flag {
        let v = engine.map(|e| e.supports_streaming()).unwrap_or(false);
        f.store(v, Ordering::Release);
    }
}

fn model_needs_reload(prev: &WorkerConfig, next: &WorkerConfig) -> bool {
    prev.model_path != next.model_path
        || prev.use_gpu != next.use_gpu
        || prev.engine != next.engine
        || prev.threads != next.threads
}

fn apply_deferred_cfg(
    cfg: &mut WorkerConfig,
    engine: &mut Option<AsrEngine>,
    live_streaming_flag: &Option<Arc<AtomicBool>>,
    pending_cfg: Option<WorkerConfig>,
) {
    let Some(next) = pending_cfg else {
        return;
    };
    let reload = model_needs_reload(cfg, &next);
    *cfg = next;
    if reload {
        *engine = None;
    } else if let Some(eng) = engine.as_mut() {
        eng.update_runtime(cfg);
    }
    update_streaming_flag(live_streaming_flag, engine.as_ref());
}

fn ensure_local_engine(
    engine: &mut Option<AsrEngine>,
    cfg: &WorkerConfig,
    live_streaming_flag: &Option<Arc<AtomicBool>>,
) -> Result<()> {
    if engine.is_some() {
        return Ok(());
    }
    let t0 = Instant::now();
    let mut eng = AsrEngine::load(cfg)?;
    if eng.is_gpu {
        eng.prewarm();
    }
    eprintln!(
        "[asr] loaded {} ({}, stream={}) in {:.0} ms",
        cfg.model_path.display(),
        eng.backend_label(),
        eng.supports_streaming(),
        t0.elapsed().as_secs_f64() * 1000.0
    );
    *engine = Some(eng);
    update_streaming_flag(live_streaming_flag, engine.as_ref());
    Ok(())
}

fn is_cancelled(cancel_session: &Option<Arc<AtomicU64>>, session_id: u64) -> bool {
    cancel_session
        .as_ref()
        .map(|c| c.load(Ordering::Acquire) == session_id)
        .unwrap_or(false)
}

/// Spawns the ASR worker. Preloads local weights on startup (when `unload_after_minutes == 0`)
/// so the GPU pipeline is warm for instant live streaming, and handles both one-shot and
/// incremental `StreamBegin..StreamFinish` sessions without blocking capture.
pub fn spawn_worker(
    initial: WorkerConfig,
    live_streaming_flag: Option<Arc<AtomicBool>>,
    cancel_session: Option<Arc<AtomicU64>>,
    jobs: Receiver<AsrMsg>,
    configs: Receiver<WorkerConfig>,
    results: Sender<WorkerResult>,
) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("asr-worker".into())
        .spawn(move || {
            #[cfg(windows)]
            // SAFETY: GetCurrentThread() returns a pseudo-handle valid for this thread's lifetime.
            unsafe {
                if SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) == 0 {
                    eprintln!(
                        "[asr] SetThreadPriority failed: {}",
                        std::io::Error::last_os_error()
                    );
                }
            }

            let mut cfg = initial;
            let mut engine: Option<AsrEngine> = None;
            let mut last_used = Instant::now();

            let preload_local = cfg.unload_after_minutes == 0
                && (cfg.engine == crate::config::Engine::Local
                    || (cfg.engine == crate::config::Engine::FastLocal
                        && cfg.fast_cmd.trim().is_empty()))
                && cfg.model_path.exists();
            if preload_local {
                thread::sleep(Duration::from_millis(250));
                if let Err(e) = ensure_local_engine(&mut engine, &cfg, &live_streaming_flag) {
                    eprintln!("[asr] startup preload failed: {e:#}");
                }
            }
            update_streaming_flag(&live_streaming_flag, engine.as_ref());

            let mut configs_open = true;
            let mut next_msg: Option<AsrMsg> = None;

            loop {
                let msg = if let Some(pending) = next_msg.take() {
                    pending
                } else {
                    let idle_check = engine.is_some() && cfg.unload_after_minutes > 0;
                    let tick = if idle_check {
                        Duration::from_secs(15)
                    } else {
                        Duration::from_secs(86_400)
                    };
                    let never_cfg = crossbeam_channel::never::<WorkerConfig>();
                    let cfg_rx = if configs_open { &configs } else { &never_cfg };
                    crossbeam_channel::select! {
                        recv(cfg_rx) -> m => {
                            match m {
                                Ok(new_cfg) => {
                                    apply_deferred_cfg(&mut cfg, &mut engine, &live_streaming_flag, Some(new_cfg));
                                }
                                Err(_) => {
                                    configs_open = false;
                                }
                            }
                            continue;
                        }
                        recv(jobs) -> m => {
                            let Ok(msg) = m else { break };
                            msg
                        }
                        recv(crossbeam_channel::after(tick)) -> _ => {
                            if idle_check {
                                let idle_for = last_used.elapsed();
                                if idle_for >= Duration::from_secs(cfg.unload_after_minutes * 60) {
                                    engine = None;
                                    update_streaming_flag(&live_streaming_flag, None);
                                    eprintln!("[asr] unloaded model after {} min idle", idle_for.as_secs() / 60);
                                }
                            }
                            continue;
                        }
                    }
                };

                match msg {
                    AsrMsg::OneShot(job) => {
                        if job.audio_16k.is_empty() {
                            let _ = results.send(WorkerResult::Complete {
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
                        let need_local = cfg.engine == crate::config::Engine::Local
                            || (cfg.engine == crate::config::Engine::FastLocal
                                && !use_external_fast);
                        if need_local {
                            if let Err(e) = ensure_local_engine(&mut engine, &cfg, &live_streaming_flag) {
                                let _ = results.send(WorkerResult::Complete {
                                    session_id: job.session_id,
                                    outcome: Err(format!("{e:#}")),
                                });
                                continue;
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
                                let _ = results.send(WorkerResult::Complete {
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
                                let _ = results.send(WorkerResult::Complete {
                                    session_id: job.session_id,
                                    outcome: Err(format!("{e:#}")),
                                });
                            }
                        }
                        last_used = Instant::now();
                    }

                    AsrMsg::StreamBegin { session_id } => {
                        if is_cancelled(&cancel_session, session_id) {
                            continue;
                        }
                        last_used = Instant::now();
                        let use_external_fast = cfg.engine == crate::config::Engine::FastLocal
                            && !cfg.fast_cmd.trim().is_empty();
                        let need_local = cfg.engine == crate::config::Engine::Local
                            || (cfg.engine == crate::config::Engine::FastLocal
                                && !use_external_fast);
                        if need_local {
                            if let Err(e) = ensure_local_engine(&mut engine, &cfg, &live_streaming_flag) {
                                let _ = results.send(WorkerResult::Complete {
                                    session_id,
                                    outcome: Err(format!("{e:#}")),
                                });
                                continue;
                            }
                        }
                        let (pending_cfg, superseded) = if engine
                            .as_ref()
                            .map(|e| e.supports_streaming())
                            .unwrap_or(false)
                        {
                            let eng = engine.as_mut().unwrap();
                            run_live_stream(
                                eng,
                                session_id,
                                &cancel_session,
                                &jobs,
                                &configs,
                                &mut configs_open,
                                &results,
                            )
                        } else {
                            run_buffered_fallback(
                                &mut engine,
                                &cfg,
                                use_external_fast,
                                session_id,
                                &cancel_session,
                                &jobs,
                                &configs,
                                &mut configs_open,
                                &results,
                            )
                        };
                        apply_deferred_cfg(&mut cfg, &mut engine, &live_streaming_flag, pending_cfg);
                        next_msg = superseded;
                        last_used = Instant::now();
                    }

                    AsrMsg::StreamChunk { .. }
                    | AsrMsg::StreamFinish { .. }
                    | AsrMsg::StreamCancel { .. } => {}
                }
            }
        })
        .expect("failed to spawn asr worker")
}

/// Runs an incremental live stream (`StreamBegin -> StreamChunk* -> StreamFinish`) inside a
/// stack frame so `Stream<'_>` safely borrows `AsrEngine::session`.
fn run_live_stream(
    eng: &mut AsrEngine,
    session_id: u64,
    cancel_session: &Option<Arc<AtomicU64>>,
    jobs: &Receiver<AsrMsg>,
    configs: &Receiver<WorkerConfig>,
    configs_open: &mut bool,
    results: &Sender<WorkerResult>,
) -> (Option<WorkerConfig>, Option<AsrMsg>) {
    let is_parakeet = eng.arch == "parakeet";
    let _ = is_parakeet;
    let arch = eng.arch.clone();
    let lang = eng
        .language
        .clone()
        .or_else(|| eng.default_lang.clone())
        .unwrap_or_default();
    let mut deferred_cfg: Option<WorkerConfig> = None;
    let mut stream = match eng.open_stream() {
        Ok(s) => s,
        Err(e) => {
            let _ = results.send(WorkerResult::Complete {
                session_id,
                outcome: Err(format!("starting stream: {e:#}")),
            });
            return (None, None);
        }
    };
    let mut fed_samples = 0usize;
    let mut last_partial = String::new();
    let never_cfg = crossbeam_channel::never::<WorkerConfig>();

    loop {
        if is_cancelled(cancel_session, session_id) {
            drop(stream);
            return (deferred_cfg, None);
        }
        let cfg_rx = if *configs_open { configs } else { &never_cfg };
        let msg = crossbeam_channel::select! {
            recv(cfg_rx) -> c => {
                match c {
                    Ok(nc) => deferred_cfg = Some(nc),
                    Err(_) => *configs_open = false,
                }
                continue;
            }
            recv(jobs) -> m => match m {
                Ok(v) => v,
                Err(_) => return (deferred_cfg, None),
            },
            recv(crossbeam_channel::after(Duration::from_millis(100))) -> _ => continue,
        };
        if is_cancelled(cancel_session, session_id) {
            drop(stream);
            return (deferred_cfg, Some(msg).filter(|m| matches!(m, AsrMsg::StreamBegin { .. })));
        }

        match msg {
            AsrMsg::StreamChunk {
                session_id: sid,
                audio_16k,
            } if sid == session_id => {
                if audio_16k.is_empty() {
                    continue;
                }
                fed_samples += audio_16k.len();
                match stream.feed(&audio_16k) {
                    Ok(upd) => {
                        if upd.result_changed {
                            let txt = stream.text().full.trim().to_string();
                            if !txt.is_empty() && txt != last_partial {
                                last_partial = txt.clone();
                                let _ = results.send(WorkerResult::Partial {
                                    session_id,
                                    text: txt,
                                });
                            }
                        }
                    }
                    Err(e) => {
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Err(format!("stream feed failed: {e:#}")),
                        });
                        return (deferred_cfg, None);
                    }
                }
            }
            AsrMsg::StreamFinish {
                session_id: sid,
                tail_16k,
                ..
            } if sid == session_id => {
                let t_fin = Instant::now();
                fed_samples += tail_16k.len();
                if !tail_16k.is_empty() {
                    if let Err(e) = stream.feed(&tail_16k) {
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Err(format!("stream tail failed: {e:#}")),
                        });
                        return (deferred_cfg, None);
                    }
                }
                match stream.finalize() {
                    Ok(_) => {
                        let text = stream.text().full.trim().to_string();
                        let fin_ms = t_fin.elapsed().as_millis() as u64;
                        let audio_secs = fed_samples as f64 / 16_000.0;
                        eprintln!(
                            "[asr] stream s={} {:.1}s audio -> {} ms release-to-ready ({})",
                            session_id, audio_secs, fin_ms, arch
                        );
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Ok(Transcript {
                                seq: 0,
                                text,
                                transcribe_ms: fin_ms,
                                language: lang.clone(),
                                speaker: None,
                            }),
                        });
                    }
                    Err(e) => {
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Err(format!("stream finalize failed: {e:#}")),
                        });
                    }
                }
                return (deferred_cfg, None);
            }
            AsrMsg::StreamCancel { session_id: sid } if sid == session_id => {
                drop(stream);
                return (deferred_cfg, None);
            }
            AsrMsg::StreamBegin { session_id: new_id } if new_id != session_id => {
                drop(stream);
                return (deferred_cfg, Some(AsrMsg::StreamBegin { session_id: new_id }));
            }
            AsrMsg::OneShot(job) => {
                let _ = results.send(WorkerResult::Complete {
                    session_id: job.session_id,
                    outcome: Err("engine busy with active stream".into()),
                });
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_buffered_fallback(
    engine: &mut Option<AsrEngine>,
    cfg: &WorkerConfig,
    use_external_fast: bool,
    session_id: u64,
    cancel_session: &Option<Arc<AtomicU64>>,
    jobs: &Receiver<AsrMsg>,
    configs: &Receiver<WorkerConfig>,
    configs_open: &mut bool,
    results: &Sender<WorkerResult>,
) -> (Option<WorkerConfig>, Option<AsrMsg>) {
    let mut deferred_cfg: Option<WorkerConfig> = None;
    let mut buf = Vec::new();
    let never_cfg = crossbeam_channel::never::<WorkerConfig>();
    loop {
        if is_cancelled(cancel_session, session_id) {
            return (deferred_cfg, None);
        }
        let cfg_rx = if *configs_open { configs } else { &never_cfg };
        let msg = crossbeam_channel::select! {
            recv(cfg_rx) -> c => {
                match c {
                    Ok(nc) => deferred_cfg = Some(nc),
                    Err(_) => *configs_open = false,
                }
                continue;
            }
            recv(jobs) -> m => match m {
                Ok(v) => v,
                Err(_) => return (deferred_cfg, None),
            },
            recv(crossbeam_channel::after(Duration::from_millis(100))) -> _ => continue,
        };
        if is_cancelled(cancel_session, session_id) {
            return (deferred_cfg, Some(msg).filter(|m| matches!(m, AsrMsg::StreamBegin { .. })));
        }
        match msg {
            AsrMsg::StreamChunk {
                session_id: sid,
                audio_16k,
            } if sid == session_id => buf.extend_from_slice(&audio_16k),
            AsrMsg::StreamFinish {
                session_id: sid,
                tail_16k,
                prompt_override,
            } if sid == session_id => {
                buf.extend_from_slice(&tail_16k);
                let t0 = Instant::now();
                let out = if cfg.engine == crate::config::Engine::Cloud {
                    crate::cloud::transcribe(&buf, &cfg.cloud, &cfg.language)
                } else if use_external_fast {
                    transcribe_fast_cmd(&buf, &cfg.fast_cmd)
                } else if let Some(eng) = engine.as_mut() {
                    eng.transcribe_with_prompt(&buf, prompt_override.as_deref())
                } else {
                    Err(anyhow::anyhow!("ASR engine unavailable"))
                };
                match out {
                    Ok((text, language)) => {
                        let ms = t0.elapsed().as_millis() as u64;
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Ok(Transcript {
                                seq: 0,
                                text,
                                transcribe_ms: ms,
                                language,
                                speaker: None,
                            }),
                        });
                    }
                    Err(e) => {
                        let _ = results.send(WorkerResult::Complete {
                            session_id,
                            outcome: Err(format!("{e:#}")),
                        });
                    }
                }
                return (deferred_cfg, None);
            }
            AsrMsg::StreamCancel { session_id: sid } if sid == session_id => {
                return (deferred_cfg, None);
            }
            AsrMsg::StreamBegin { session_id: new_id } if new_id != session_id => {
                return (deferred_cfg, Some(AsrMsg::StreamBegin { session_id: new_id }));
            }
            AsrMsg::OneShot(job) => {
                let _ = results.send(WorkerResult::Complete {
                    session_id: job.session_id,
                    outcome: Err("engine busy with active stream".into()),
                });
            }
            _ => {}
        }
    }
}

fn split_command_tokens(cmd_template: &str) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;

    for ch in cmd_template.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            in_token = true;
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            in_token = true;
        } else if ch.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut cur));
                in_token = false;
            }
        } else {
            cur.push(ch);
            in_token = true;
        }
    }
    if quote.is_some() {
        anyhow::bail!("[model] fast_cmd has an unclosed quote");
    }
    if in_token {
        tokens.push(cur);
    }
    Ok(tokens)
}

/// Runs an external fast local CLI engine (e.g. `sherpa-onnx-offline` / Parakeet / SenseVoice)
/// over a temporary 16 kHz mono WAV file and captures stdout.
pub fn transcribe_fast_cmd(audio_16k: &[f32], cmd_template: &str) -> Result<(String, String)> {
    let parts = split_command_tokens(cmd_template)?;
    if parts.is_empty() {
        anyhow::bail!("[model] fast_cmd is empty");
    }
    let (file, wav_path) = create_private_temp_file("grim-fast", "wav")?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: crate::audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut w = hound::WavWriter::new(std::io::BufWriter::new(file), spec)?;
        for &s in audio_16k {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()?;
    }

    let wav_str = wav_path.to_string_lossy().into_owned();
    let expanded: Vec<String> = parts
        .into_iter()
        .map(|tok| tok.replace("{wav}", &wav_str))
        .collect();
    let mut cmd = std::process::Command::new(&expanded[0]);
    for arg in &expanded[1..] {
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
    let out = out.with_context(|| format!("running fast_cmd '{}'", expanded[0]))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("fast_cmd failed: {}", err.trim());
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((txt, String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg(engine: crate::config::Engine) -> WorkerConfig {
        WorkerConfig {
            engine,
            cloud: crate::config::CloudConfig::default(),
            model_path: PathBuf::from("models/nonexistent.gguf"),
            threads: 1,
            language: "en".into(),
            initial_prompt: String::new(),
            dictionary: Vec::new(),
            replacements: Vec::new(),
            flash_attn: false,
            use_gpu: false,
            beam_size: 1,
            unload_after_minutes: 0,
            fast_cmd: String::new(),
        }
    }

    #[test]
    fn model_display_strips_ggml_prefix() {
        assert_eq!(
            model_display_name(Path::new("models/parakeet-unified-en-0.6b-Q8_0.gguf")),
            "parakeet-unified-en-0.6b-Q8_0"
        );
        assert_eq!(
            model_display_name(Path::new("models/ggml-base-q5_1.bin")),
            "base-q5_1"
        );
    }

    #[test]
    fn model_supports_streaming_is_case_insensitive() {
        assert!(model_supports_streaming(Path::new(
            "models/Parakeet-Unified-En-0.6b-Q8_0.gguf"
        )));
        assert!(!model_supports_streaming(Path::new("models/ggml-small-q5_1.bin")));
    }

    #[test]
    fn split_command_tokens_respects_quotes_and_spaces() {
        let parts = split_command_tokens("\"C:\\Program Files\\asr.exe\" --wav \"{wav}\"").unwrap();
        assert_eq!(parts, vec!["C:\\Program Files\\asr.exe", "--wav", "{wav}"]);
        assert!(split_command_tokens("\"unclosed").is_err());
    }

    #[test]
    fn build_parakeet_vocab_wires_dictionary_and_sounds_like() {
        let dict = vec!["Grim".into(), "Technical Guruji".into()];
        let repls = vec![
            ("technical rule".into(), "Technical Guruji".into()),
            ("x".into(), "Short".into()),
        ];
        let (vocab, sounds_like) = build_parakeet_vocab(&dict, &repls);
        assert_eq!(vocab, vec!["Grim", "Technical Guruji", "Short"]);
        assert_eq!(sounds_like, vec![(1, "technical rule".into())]);
    }

    #[test]
    fn buffered_stream_handles_cancel_supersede_busy_and_closed_configs() {
        let (job_tx, job_rx) = crossbeam_channel::bounded::<AsrMsg>(8);
        let (cfg_tx, cfg_rx) = crossbeam_channel::unbounded::<WorkerConfig>();
        let (res_tx, res_rx) = crossbeam_channel::unbounded::<WorkerResult>();
        let cancel = Arc::new(AtomicU64::new(0));

        let handle = spawn_worker(
            test_cfg(crate::config::Engine::Cloud),
            None,
            Some(cancel.clone()),
            job_rx,
            cfg_rx,
            res_tx,
        );

        // 1) Start stream 1 and drop cfg_tx mid-stream: must NOT spin CPU.
        job_tx.send(AsrMsg::StreamBegin { session_id: 1 }).unwrap();
        job_tx
            .send(AsrMsg::StreamChunk {
                session_id: 1,
                audio_16k: vec![0.1; 160],
            })
            .unwrap();
        drop(cfg_tx);

        // 2) OneShot mid-stream gets busy error rather than hanging.
        job_tx
            .send(AsrMsg::OneShot(AsrJob {
                session_id: 99,
                seq: 0,
                audio_16k: vec![0.1; 160],
                speaker: None,
                prompt_override: None,
            }))
            .unwrap();
        match res_rx.recv_timeout(Duration::from_secs(2)).unwrap() {
            WorkerResult::Complete {
                session_id: 99,
                outcome: Err(msg),
            } => assert!(msg.contains("busy")),
            _ => panic!("expected busy error for OneShot mid-stream"),
        }

        // 3) Out-of-band cancel unblocks session 1 cleanly; superseding session 2 also works.
        cancel.store(1, Ordering::Release);
        job_tx.send(AsrMsg::StreamBegin { session_id: 2 }).unwrap();
        job_tx.send(AsrMsg::StreamBegin { session_id: 3 }).unwrap();
        job_tx
            .send(AsrMsg::StreamCancel { session_id: 3 })
            .unwrap();
        job_tx
            .send(AsrMsg::OneShot(AsrJob {
                session_id: 100,
                seq: 0,
                audio_16k: Vec::new(),
                speaker: None,
                prompt_override: None,
            }))
            .unwrap();
        match res_rx.recv_timeout(Duration::from_secs(2)).unwrap() {
            WorkerResult::Complete {
                session_id: 100,
                outcome: Ok(tr),
            } => assert!(tr.text.is_empty()),
            _ => panic!("expected worker to recover after cancel + supersede"),
        }

        drop(job_tx);
        handle.join().unwrap();
    }
}
