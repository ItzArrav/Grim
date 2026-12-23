//! grim - low-memory local dictation for Windows.
//!
//! Hold (or toggle) a hotkey, speak English or Hindi, and the transcript is pasted
//! into whatever app has focus. Local-only: audio never leaves the machine.
//!
//! Process layout:
//! - main thread: orchestrator loop (hotkey events, ASR results, tray/UI commands)
//! - hotkey-hook thread: WH_KEYBOARD_LL message pump
//! - asr-worker thread: owns the whisper model, below-normal priority
//! - tray thread: tray icon + Win32 message pump
//! - ui-manager thread: creates the egui dashboard only when asked, then goes back to sleep
//!
//! Release builds are compiled as a Windows GUI app (`windows_subsystem = "windows"`): no
//! console window, it just sits in the tray. Debug builds keep the console for logs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod asr;
mod audio;
mod cloud;
mod config;
mod foreground;
mod history;
mod hotkey;
mod icon;
mod inject;
mod postprocess;
mod state;
mod tray;
mod ui;

use anyhow::{Context, Result};
use crossbeam_channel as channel;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use config::{ActivationMode, Config};
use history::HistoryEntry;
use hotkey::{HotkeyEvent, Trigger};
use state::{lock, AppCommand, NoticeKind, Phase, Shared, UiRequest};

fn main() {
    attach_parent_console();
    if let Err(e) = run() {
        report_fatal(&format!("{e:#}"));
        std::process::exit(1);
    }
}

/// The release build is a GUI app, so it has no console of its own. When it is started from a
/// terminal (--help, --file, --sniff-keys, ...), attach to that console so output is visible;
/// when it is double-clicked, nothing is shown and it just runs in the tray.
fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        // Fails harmlessly when there is no parent console or we already have one.
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Without a console a startup failure would be invisible, so show a message box instead.
fn report_fatal(msg: &str) {
    eprintln!("[grim] fatal: {msg}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        // SAFETY: plain Win32 calls; strings are NUL-terminated and outlive the call.
        let has_console = unsafe { !GetConsoleWindow().is_null() };
        if !has_console {
            let title = wide("Grim");
            let text = wide(&format!("Grim could not start:\n\n{msg}"));
            unsafe {
                MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
            }
        }
    }
}

fn run() -> Result<()> {
    // Be per-monitor DPI aware from the start so window sizes computed in points match the
    // real display (winit would set the same context later, but we need it before that).
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let cli = parse_args()?;
    // Absolute so the dashboard, history file and wav folder all agree on one location
    // regardless of the working directory the app was started from.
    let config_path = std::path::absolute(&cli.config).unwrap_or_else(|_| cli.config.clone());
    let cfg = Config::load(&config_path)?;
    let model_path = cfg.model_path(&config_path);

    if cli.list_devices {
        println!("input devices:");
        for (i, name) in audio::list_input_devices()?.iter().enumerate() {
            println!("  [{i}] {name}");
        }
        return Ok(());
    }

    if let Some(wav) = &cli.file {
        return transcribe_file(&cfg, &model_path, wav);
    }

    if cli.test_mic {
        return test_mic(&cfg);
    }

    if let Some(path) = &cli.export_icon {
        icon::write_ico(path).with_context(|| format!("writing {}", path.display()))?;
        println!("wrote {}", path.display());
        return Ok(());
    }

    if cli.sniff_keys {
        let trigger = Trigger::parse(&cfg.hotkey.trigger).ok();
        match &trigger {
            Some(t) => println!(
                "grim --sniff-keys \u{2014} watching raw keyboard input. Configured trigger: '{}' = {}",
                cfg.hotkey.trigger,
                t.describe()
            ),
            None => println!(
                "grim --sniff-keys \u{2014} watching raw keyboard input. (hotkey.trigger '{}' is not valid, showing keys only)",
                cfg.hotkey.trigger
            ),
        }
        println!("Press the Copilot key once, then also try Win+C. Keys nothing is swallowing; Ctrl+C quits.\n");
        let handle = hotkey::spawn_sniffer(trigger).context("installing keyboard sniffer")?;
        let _ = handle.join();
        return Ok(());
    }

    let trigger = Trigger::parse(&cfg.hotkey.trigger).with_context(|| {
        format!(
            "invalid hotkey.trigger '{}' in {}",
            cfg.hotkey.trigger,
            config_path.display()
        )
    })?;

    // Single instance: a second `grim` (or double-click) opens the running instance's dashboard.
    let primary = match try_become_primary() {
        Some(handles) => handles,
        None => {
            signal_existing_show();
            println!("Grim is already running \u{2014} opening its dashboard.");
            return Ok(());
        }
    };

    let (app_tx, app_rx) = channel::unbounded::<AppCommand>();
    let (ui_tx, ui_rx) = channel::unbounded::<UiRequest>();
    let shared = Shared::new(config_path.clone(), cfg.clone(), ui_tx.clone(), app_tx.clone());

    // Dashboard window manager (sleeps until UiRequest::Open).
    ui::spawn_manager(shared.clone(), ui_rx);

    // System tray icon (menu: Open Grim - Start / stop dictation - Quit).
    if let Err(e) = tray::spawn(shared.clone()) {
        eprintln!("[grim] tray icon unavailable: {e:#}");
    }

    // Second-instance "show dashboard" signal (named Win32 event).
    if !primary.event.is_null() {
        let h = primary.event as usize;
        let tx = app_tx.clone();
        let _ = std::thread::Builder::new()
            .name("show-event".into())
            .spawn(move || unsafe {
                let ev = h as windows_sys::Win32::Foundation::HANDLE;
                loop {
                    if windows_sys::Win32::System::Threading::WaitForSingleObject(
                        ev,
                        windows_sys::Win32::System::Threading::INFINITE,
                    ) != 0
                    {
                        break;
                    }
                    if tx.send(AppCommand::OpenUi).is_err() {
                        break;
                    }
                }
            });
    }

    let mode_label = match cfg.hotkey.mode {
        ActivationMode::PushToTalk => "push-to-talk (hold)",
        ActivationMode::Toggle => "toggle (press to start / stop)",
    };
    println!("grim \u{2014} local dictation (English + Hindi)");
    println!("  trigger : {} \u{2014} {}", trigger.describe(), mode_label);
    println!("  model   : {}", model_path.display());
    println!(
        "  engine  : {}",
        match cfg.model.engine {
            config::Engine::Local => "local (whisper.cpp)".to_string(),
            config::Engine::Cloud => format!("cloud ({})", cfg.cloud.model),
        }
    );
    println!("  language: {}", cfg.model.language);
    println!("  output  : {:?}", cfg.output.method);
    if !model_path.exists() {
        println!("  ! model file not found \u{2014} run scripts/fetch-model.ps1 or set [model] path in the config");
    }
    println!("  tray icon is active; --ui opens the dashboard, Ctrl+C quits");
    println!();

    // 1) Global hotkey hook thread.
    let (hk_tx, hk_rx) = channel::unbounded::<HotkeyEvent>();
    hotkey::spawn(trigger, hk_tx).context("installing keyboard hook")?;

    // 2) ASR worker thread (owns the model). Jobs are bounded so rapid clips can't grow memory;
    //    config updates go through a separate unbounded channel and apply between clips.
    let (job_tx, job_rx) = channel::bounded::<Vec<f32>>(4);
    let (worker_cfg_tx, worker_cfg_rx) = channel::unbounded::<asr::WorkerConfig>();
    let (res_tx, res_rx) = channel::unbounded::<std::result::Result<asr::Transcript, String>>();
    let initial_worker_cfg = worker_config(&cfg, &model_path);
    asr::spawn_worker(initial_worker_cfg, job_rx, worker_cfg_rx, res_tx);

    let mut core = Core {
        shared: shared.clone(),
        cfg,
        config_path: config_path.clone(),
        job_tx,
        worker_cfg_tx,
        recorder: None,
        started_at: None,
        pending: VecDeque::new(),
    };
    core.refresh_phase();

    if cli.ui {
        shared.show_ui();
    }

    loop {
        channel::select! {
            recv(hk_rx) -> msg => {
                let Ok(ev) = msg else { break };
                match (core.cfg.hotkey.mode, ev) {
                    // Push-to-talk: hold to record, release to transcribe.
                    (ActivationMode::PushToTalk, HotkeyEvent::Pressed) => core.start_recording(),
                    (ActivationMode::PushToTalk, HotkeyEvent::Released) => core.stop_recording(),
                    // Toggle: first press starts, second press stops.
                    (ActivationMode::Toggle, HotkeyEvent::Pressed) => core.toggle(),
                    (ActivationMode::Toggle, HotkeyEvent::Released) => {}
                }
            }
            recv(res_rx) -> msg => {
                let Ok(result) = msg else { break };
                core.on_result(result);
            }
            recv(app_rx) -> msg => {
                let Ok(cmd) = msg else { break };
                match cmd {
                    AppCommand::OpenUi => shared.show_ui(),
                    AppCommand::Toggle => core.toggle(),
                    AppCommand::Cancel => core.cancel(),
                    AppCommand::SaveConfig(new_cfg) => core.apply_config(*new_cfg),
                    AppCommand::Quit => {
                        println!("[grim] quitting");
                        break;
                    }
                }
            }
        }
    }

    // Keep the singleton mutex handle alive until the loop exits.
    drop(primary);
    Ok(())
}

// --------------------------- orchestrator state ---------------------------

struct JobMeta {
    audio_ms: u64,
    app: String,
    model: String,
}

struct Core {
    shared: Arc<Shared>,
    cfg: Config,
    config_path: PathBuf,
    job_tx: channel::Sender<Vec<f32>>,
    worker_cfg_tx: channel::Sender<asr::WorkerConfig>,
    recorder: Option<audio::Recording>,
    started_at: Option<Instant>,
    /// One meta per queued/in-flight clip, in FIFO order (the worker answers in order).
    pending: VecDeque<JobMeta>,
}

fn worker_config(cfg: &Config, model_path: &Path) -> asr::WorkerConfig {
    asr::WorkerConfig {
        engine: cfg.model.engine,
        cloud: cfg.cloud.clone(),
        model_path: model_path.to_path_buf(),
        threads: cfg.model.threads,
        language: cfg.model.language.clone(),
        initial_prompt: cfg.text.initial_prompt.clone(),
        flash_attn: cfg.model.flash_attn,
        use_gpu: cfg.model.use_gpu,
        beam_size: cfg.model.beam_size,
        unload_after_minutes: cfg.model.unload_after_minutes,
    }
}

impl Core {
    fn refresh_phase(&self) {
        let phase = if let Some(t) = self.started_at {
            Phase::Recording { started: t }
        } else if !self.pending.is_empty() {
            Phase::Transcribing {
                queued: self.pending.len(),
            }
        } else {
            Phase::Idle
        };
        let (tip, status) = match &phase {
            Phase::Idle => ("Grim - ready", 0),
            Phase::Recording { .. } => ("Grim - listening (mic on)...", 1),
            Phase::Transcribing { .. } => ("Grim - transcribing...", 2),
        };
        self.shared.set_phase(phase);
        self.shared.set_tray_status(tip, status);
    }

    fn start_recording(&mut self) {
        if self.recorder.is_some() {
            return;
        }
        match audio::start(&self.cfg.audio, self.shared.level.clone()) {
            Ok(rec) => {
                self.recorder = Some(rec);
                self.started_at = Some(Instant::now());
                self.refresh_phase();
            }
            Err(e) => {
                eprintln!("[grim] audio error: {e:#}");
                self.shared
                    .notice(NoticeKind::Error, format!("Microphone error: {e:#}"));
            }
        }
    }

    fn stop_recording(&mut self) {
        let Some(rec) = self.recorder.take() else {
            return;
        };
        let started = self.started_at.take();
        let (mono, rate) = rec.stop();
        let recorded_for = started.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);

        if recorded_for < 0.35 || mono.len() < (rate as usize / 3) {
            eprintln!("[grim] clip too short ({recorded_for:.2}s) \u{2014} ignored");
            self.shared
                .notice(NoticeKind::Info, "Too short \u{2014} hold the key while you speak");
            self.refresh_phase();
            return;
        }

        let audio16k = audio::resample_to_16k(&mono, rate);
        let level = audio::rms(&audio16k);
        if level < 0.0008 {
            eprintln!("[grim] clip is silent (rms {level:.5}) - ignored");
            let dev = if self.cfg.audio.device.trim().is_empty() {
                audio::default_input_device_name().unwrap_or_else(|| "default microphone".into())
            } else {
                self.cfg.audio.device.clone()
            };
            let short: String = if dev.chars().count() > 36 {
                format!("{}...", dev.chars().take(33).collect::<String>())
            } else {
                dev
            };
            self.shared.notice(
                NoticeKind::Info,
                format!("Didn't hear anything from {short} - try --test-mic"),
            );
            self.refresh_phase();
            return;
        }

        // Optional WAV dump for building a test corpus / benchmarking.
        // Relative folders are resolved next to grim.toml, like the model path.
        if !self.cfg.audio.wav_dir.trim().is_empty() {
            let mut dir = PathBuf::from(self.cfg.audio.wav_dir.trim());
            if dir.is_relative() {
                if let Some(parent) = self.config_path.parent() {
                    dir = parent.join(dir);
                }
            }
            if let Err(e) = dump_wav(&audio16k, &dir) {
                eprintln!("[grim] wav dump failed: {e:#}");
            }
        }

        let audio_ms = (audio16k.len() as u64 * 1000) / audio::TARGET_RATE as u64;
        let app = foreground::foreground_app();
        let model = asr::model_display_name(&self.cfg.model_path(&self.config_path));
        let secs = audio16k.len() as f32 / audio::TARGET_RATE as f32;
        println!("\u{2026} transcribing {secs:.1}s of audio");

        match self.job_tx.try_send(audio16k) {
            Ok(()) => self.pending.push_back(JobMeta {
                audio_ms,
                app,
                model,
            }),
            Err(channel::TrySendError::Full(_)) => {
                eprintln!("[grim] transcription backlog is full (4 clips) \u{2014} clip dropped");
                self.shared
                    .notice(NoticeKind::Info, "Still transcribing \u{2014} clip dropped");
            }
            Err(channel::TrySendError::Disconnected(_)) => {
                eprintln!("[grim] asr worker is gone");
            }
        }
        self.refresh_phase();
    }

    fn toggle(&mut self) {
        if self.recorder.is_some() {
            self.stop_recording();
        } else {
            self.start_recording();
        }
    }

    /// Drops the active recording without transcribing (Esc in the UI, tray, ...).
    fn cancel(&mut self) {
        if let Some(rec) = self.recorder.take() {
            drop(rec);
            self.shared.level.store(0.0f32.to_bits(), Ordering::Relaxed);
            self.started_at = None;
            eprintln!("[grim] recording cancelled");
            self.shared
                .notice(NoticeKind::Info, "Cancelled \u{2014} nothing was pasted");
            self.refresh_phase();
        }
    }

    fn on_result(&mut self, result: std::result::Result<asr::Transcript, String>) {
        let meta = self.pending.pop_front();
        match result {
            Ok(tr) => {
                let text = postprocess::clean(&tr.text, &self.cfg.text);
                if text.is_empty() {
                    println!("\u{bb} (nothing recognized)");
                    self.shared
                        .notice(NoticeKind::Info, "Nothing recognized \u{2014} try speaking a little louder");
                } else {
                    let words = text.split_whitespace().count();
                    let target = if foreground::foreground_is_self() && !self.shared.ui_text_focused() {
                        // Focused on Grim's own dashboard: keep the text in history only.
                        self.shared.notice(
                            NoticeKind::Info,
                            format!("Saved to history \u{2014} {words} {}", if words == 1 { "word" } else { "words" }),
                        );
                        Ok(())
                    } else {
                        inject::deliver(&text, self.cfg.output.method, self.cfg.output.restore_clipboard)
                    };
                    match target {
                        Ok(()) => {
                            println!("\u{bb} {text}");
                            let verb = match self.cfg.output.method {
                                config::OutputMethod::Paste => "Pasted",
                                config::OutputMethod::Type => "Typed",
                            };
                            self.shared.notice(
                                NoticeKind::Success,
                                format!("{verb} at cursor \u{2014} {words} {}", if words == 1 { "word" } else { "words" }),
                            );
                        }
                        Err(e) => {
                            eprintln!("\u{bb} {text}");
                            eprintln!("  ! could not inject text: {e:#}");
                            self.shared
                                .notice(NoticeKind::Error, format!("Couldn't type the text: {e:#}"));
                        }
                    }
                    if let Some(m) = meta {
                        let entry = HistoryEntry {
                            ts_ms: history::now_ms(),
                            text,
                            app: m.app,
                            audio_ms: m.audio_ms,
                            transcribe_ms: tr.transcribe_ms,
                            model: m.model,
                            language: tr.language,
                        };
                        lock(&self.shared.history).push(&self.shared.history_path, entry);
                        self.shared.notify();
                    }
                }
            }
            Err(e) => {
                eprintln!("! {e}");
                self.shared
                    .notice(NoticeKind::Error, format!("Transcription failed: {e}"));
            }
        }
        self.refresh_phase();
    }

    /// Writes a new config, applies it live (hotkey hook, ASR worker, tray/UI state).
    fn apply_config(&mut self, new_cfg: Config) {
        if let Err(e) = Trigger::parse(&new_cfg.hotkey.trigger) {
            eprintln!("[grim] rejected config: {e}");
            self.shared
                .notice(NoticeKind::Error, format!("Invalid trigger: {e}"));
            return;
        }
        if let Err(e) = new_cfg.save(&self.config_path) {
            eprintln!("[grim] could not save config: {e:#}");
            self.shared
                .notice(NoticeKind::Error, format!("Couldn't save grim.toml: {e:#}"));
            return;
        }
        if let Ok(t) = Trigger::parse(&new_cfg.hotkey.trigger) {
            hotkey::set_trigger(t);
        }
        self.cfg = new_cfg.clone();
        self.shared.set_config(new_cfg);
        let _ = self.worker_cfg_tx.send(worker_config(&self.cfg, &self.cfg.model_path(&self.config_path)));
        eprintln!(
            "[grim] config applied: model={} trigger={} mode={:?} lang={} output={:?} unload_after={}m",
            asr::model_display_name(&self.cfg.model_path(&self.config_path)),
            self.cfg.hotkey.trigger,
            self.cfg.hotkey.mode,
            self.cfg.model.language,
            self.cfg.output.method,
            self.cfg.model.unload_after_minutes
        );
    }
}

fn dump_wav(audio_16k: &[f32], dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = PathBuf::from(dir).join(format!("clip-{stamp}.wav"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&path, spec)?;
    for &s in audio_16k {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_sample(v)?;
    }
    w.finalize()?;
    Ok(())
}

// --------------------------- single instance ---------------------------

struct PrimaryHandles {
    /// Held for the whole process lifetime: the named mutex is what makes Grim single-instance.
    _mutex: windows_sys::Win32::Foundation::HANDLE,
    event: windows_sys::Win32::Foundation::HANDLE,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const MUTEX_NAME: &str = "Local\\GrimSingleInstanceMutex";
const EVENT_NAME: &str = "Local\\GrimShowDashboardEvent";

/// Returns `Some` when this is the first instance, `None` when another Grim is already running.
fn try_become_primary() -> Option<PrimaryHandles> {
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW};

        let name = wide(MUTEX_NAME);
        let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if mutex.is_null() {
            // Could not create the mutex: run anyway (single-instance is best effort).
            return Some(PrimaryHandles {
                _mutex: mutex,
                event: std::ptr::null_mut(),
            });
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return None;
        }
        let ev_name = wide(EVENT_NAME);
        let event = CreateEventW(std::ptr::null(), 0, 0, ev_name.as_ptr());
        Some(PrimaryHandles { _mutex: mutex, event })
    }
}

fn signal_existing_show() {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
        let name = wide(EVENT_NAME);
        let ev = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !ev.is_null() {
            SetEvent(ev);
            CloseHandle(ev);
        }
    }
}

// --------------------------- CLI ---------------------------

#[derive(Debug, Default)]
struct Cli {
    config: PathBuf,
    /// Transcribe a WAV file once and exit (no hotkey / microphone needed).
    file: Option<PathBuf>,
    /// Print input device names and exit.
    list_devices: bool,
    /// Print every key the hook sees (without swallowing), to diagnose the Copilot key chord.
    sniff_keys: bool,
    /// Record 4 seconds from the configured microphone and report levels (no whisper).
    test_mic: bool,
    /// Write the brand mark as a multi-size .ico (used to regenerate assets/grim.ico).
    export_icon: Option<PathBuf>,
    /// Open the dashboard right away.
    ui: bool,
}

fn parse_args() -> Result<Cli> {
    let mut args = std::env::args().skip(1);
    let mut cli = Cli {
        config: config::Config::default_path(),
        ..Cli::default()
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("--config needs a path");
                };
                cli.config = PathBuf::from(p);
            }
            "--file" | "-f" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("--file needs a WAV path");
                };
                cli.file = Some(PathBuf::from(p));
            }
            "--list-devices" => cli.list_devices = true,
            "--sniff-keys" => cli.sniff_keys = true,
            "--test-mic" => cli.test_mic = true,
            "--export-icon" => {
                let Some(p) = args.next() else {
                    anyhow::bail!("--export-icon needs an output path (.ico)");
                };
                cli.export_icon = Some(PathBuf::from(p));
            }
            "--ui" => cli.ui = true,
            "--help" | "-h" => {
                println!(
                    "usage: grim [--config <grim.toml>] [--ui] [--list-devices] [--test-mic] [--file <clip.wav>] [--sniff-keys]"
                );
                println!("  (no flags)      run in the tray: hold/toggle the hotkey to dictate");
                println!("  --ui            open the dashboard window");
                println!("  --file <wav>    transcribe a WAV file once and print the text");
                println!("  --list-devices  list microphone names");
                println!("  --test-mic      record 4 s from the microphone and report levels");
                println!("  --sniff-keys    print raw key events to diagnose the Copilot key");
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument '{other}' (try --help)"),
        }
    }
    Ok(cli)
}

/// `grim --test-mic`: records 4 s from the configured (or default) input device and reports
/// levels per second, so a silent/wrong microphone is obvious without involving whisper.
fn test_mic(cfg: &Config) -> Result<()> {
    let dev = if cfg.audio.device.trim().is_empty() {
        audio::default_input_device_name().unwrap_or_else(|| "(system default)".into())
    } else {
        cfg.audio.device.clone()
    };
    println!("microphone: {dev}");
    println!("recording 4 s - speak now...");
    let level = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let rec = audio::start(&cfg.audio, level)?;
    std::thread::sleep(std::time::Duration::from_secs(4));
    let (mono, rate) = rec.stop();
    let a16 = audio::resample_to_16k(&mono, rate);
    let rms = audio::rms(&a16);
    let peak = mono.iter().fold(0f32, |a, &b| a.max(b.abs()));
    println!("captured {} samples @ {} Hz", mono.len(), rate);
    for (i, chunk) in a16.chunks(audio::TARGET_RATE as usize).enumerate() {
        println!("  {i}s  rms={:.5}", audio::rms(chunk));
    }
    println!("rms={rms:.5} peak={peak:.3}");
    if rms < 0.0008 {
        println!("SILENT - the microphone is muted, disconnected, or the wrong device.");
        println!("Try another one with [audio] device = \"...\" in grim.toml (see --list-devices).");
    } else {
        println!("microphone OK");
    }
    let path = std::env::temp_dir().join("grim-mic-test.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    if let Ok(mut w) = hound::WavWriter::create(&path, spec) {
        for &s in &a16 {
            let _ = w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        let _ = w.finalize();
        println!("saved {}", path.display());
    }
    Ok(())
}

/// `grim --file clip.wav`: runs the full model pipeline once and prints the cleaned transcript.
fn transcribe_file(cfg: &Config, model_path: &std::path::Path, wav: &std::path::Path) -> Result<()> {
    let audio16k = audio::load_wav_as_16k_mono(wav)?;
    let secs = audio16k.len() as f64 / audio::TARGET_RATE as f64;

    let mut load_ms = 0.0;
    let t1 = Instant::now();
    let (raw, lang) = if cfg.model.engine == config::Engine::Cloud {
        cloud::transcribe(&audio16k, &cfg.cloud, &cfg.model.language)?
    } else {
        let t0 = Instant::now();
        let mut engine = asr::AsrEngine::load(&asr::WorkerConfig {
            engine: config::Engine::Local,
            cloud: cfg.cloud.clone(),
            model_path: model_path.to_path_buf(),
            threads: cfg.model.threads,
            language: cfg.model.language.clone(),
            initial_prompt: cfg.text.initial_prompt.clone(),
            flash_attn: cfg.model.flash_attn,
            use_gpu: cfg.model.use_gpu,
        beam_size: cfg.model.beam_size,
            unload_after_minutes: 0,
        })?;
        load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        engine.transcribe(&audio16k)?
    };
    let ms = t1.elapsed().as_secs_f64() * 1000.0;
    let text = postprocess::clean(&raw, &cfg.text);
    println!("{text}");
    println!();
    println!(
        "[grim] {:.2}s audio | model load {:.0} ms | transcribe {:.0} ms ({:.2}x realtime) | lang={} | {} chars",
        secs,
        load_ms,
        ms,
        ms / 1000.0 / secs.max(0.001),
        lang,
        text.len()
    );
    Ok(())
}
