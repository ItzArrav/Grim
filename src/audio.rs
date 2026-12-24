//! Microphone capture: lazily opens the input device when recording starts,
//! downmixes to mono in the audio callback, and resamples to 16 kHz mono
//! (what whisper wants) only once the clip is finished.

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::config::AudioConfig;

pub const TARGET_RATE: u32 = 16_000;

struct LoopbackCapture {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
}

impl LoopbackCapture {
    fn drain_duration(&self, secs: f64) -> Vec<f32> {
        let want = (secs * self.rate as f64).round() as usize;
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let take = want.min(guard.len());
        guard.drain(..take).collect()
    }

    fn take_remaining(self) -> (Vec<f32>, u32) {
        let LoopbackCapture {
            stream,
            samples,
            rate,
        } = self;
        drop(stream);
        let mut guard = samples.lock().unwrap_or_else(|e| e.into_inner());
        (std::mem::take(&mut *guard), rate)
    }
}

pub struct Recording {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    level: Arc<AtomicU32>,
    total_captured: Arc<AtomicUsize>,
    loopback: Option<LoopbackCapture>,
    stream_prev: Mutex<Vec<f32>>,
}

impl Recording {
    pub fn total_secs(&self) -> f32 {
        self.total_captured.load(Ordering::Relaxed) as f32 / self.rate.max(1) as f32
    }

    /// Drains completed 10 ms-aligned frames once at least `min_ms` of mono audio has arrived,
    /// keeping a Lanczos-3 lookback/lookahead overlap across chunks for click-free 16 kHz audio.
    pub fn drain_incremental_16k(&self, min_ms: usize) -> Option<Vec<f32>> {
        if self.loopback.is_some() {
            return None;
        }
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let mut prev = self.stream_prev.lock().unwrap_or_else(|e| e.into_inner());
        drain_incremental_window_16k(&mut guard, &mut prev, self.rate, min_ms)
    }

    /// Drains a completed speech chunk when a natural pause (or `max_secs` cap) is reached.
    /// Returns `(mono samples, sample rate)`. When system audio loopback is active, returns mixed
    /// 16 kHz mono audio directly.
    pub fn drain_chunk_if_ready(
        &self,
        min_secs: f32,
        max_secs: f32,
        pause_ms: u32,
    ) -> Option<(Vec<f32>, u32)> {
        let (mic_16k, lb_opt) = self.drain_tracks_if_ready(min_secs, max_secs, pause_ms)?;
        if let Some(lb_16k) = lb_opt {
            return Some((mix_mono_16k(&mic_16k, &lb_16k), TARGET_RATE));
        }
        Some((mic_16k, TARGET_RATE))
    }

    /// Drains a completed chunk returning `(mic_16k, Some(loopback_16k))` for speaker diarization.
    pub fn drain_tracks_if_ready(
        &self,
        min_secs: f32,
        max_secs: f32,
        pause_ms: u32,
    ) -> Option<(Vec<f32>, Option<Vec<f32>>)> {
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let split = find_chunk_split(&guard, self.rate, min_secs, max_secs, pause_ms)?;
        let chunk: Vec<f32> = guard.drain(..split).collect();
        drop(guard);

        let chunk_secs = chunk.len() as f64 / self.rate.max(1) as f64;
        let mic_16k = resample_to_16k(&chunk, self.rate);
        if let Some(ref lb) = self.loopback {
            let lb_raw = lb.drain_duration(chunk_secs);
            let lb_16k = resample_to_16k(&lb_raw, lb.rate);
            return Some((mic_16k, Some(lb_16k)));
        }
        Some((mic_16k, None))
    }

    /// Stops capture and returns `(mic_16k, Option<loopback_16k>)` for separated diarization.
    pub fn stop_tracks(self) -> (Vec<f32>, Option<Vec<f32>>) {
        let Recording {
            stream,
            samples,
            rate,
            level,
            loopback,
            stream_prev,
            ..
        } = self;
        drop(stream);
        level.store(0.0f32.to_bits(), Ordering::Relaxed);
        let mut guard = samples.lock().unwrap_or_else(|e| e.into_inner());
        let data = std::mem::take(&mut *guard);
        drop(guard);
        let prev = std::mem::take(&mut *stream_prev.lock().unwrap_or_else(|e| e.into_inner()));

        let mic_16k = resample_tail_with_prev(&prev, &data, rate);
        let lb_opt = loopback.map(|lb| {
            let (lb_raw, lb_rate) = lb.take_remaining();
            resample_to_16k(&lb_raw, lb_rate)
        });
        (mic_16k, lb_opt)
    }

    /// Stops capture and returns (remaining mono samples, sample rate).
    pub fn stop(self) -> (Vec<f32>, u32) {
        let (mic_16k, lb_opt) = self.stop_tracks();
        if let Some(lb_16k) = lb_opt {
            if !lb_16k.is_empty() {
                return (mix_mono_16k(&mic_16k, &lb_16k), TARGET_RATE);
            }
        }
        (mic_16k, TARGET_RATE)
    }
}

/// Finds a split point (in samples) in `samples` once at least `min_secs` have accumulated.
/// Prefers the midpoint of a sustained quiet pause (`pause_ms`); falls back to the quietest
/// 120 ms window near `max_secs` so chunks always stay under whisper's 30 s single-window cap.
pub fn find_chunk_split(
    samples: &[f32],
    rate: u32,
    min_secs: f32,
    max_secs: f32,
    pause_ms: u32,
) -> Option<usize> {
    if rate == 0 || samples.is_empty() {
        return None;
    }
    let min_len = (min_secs * rate as f32).round() as usize;
    if samples.len() < min_len {
        return None;
    }
    let max_len = (max_secs * rate as f32).round() as usize;
    let frame_len = (rate as usize / 50).max(1); // 20 ms
    let n_frames = samples.len() / frame_len;
    if n_frames == 0 {
        return None;
    }

    let mut frame_rms = Vec::with_capacity(n_frames);
    let mut active = Vec::new();
    for i in 0..n_frames {
        let r = rms(&samples[i * frame_len..(i + 1) * frame_len]);
        frame_rms.push(r);
        if r >= 0.004 {
            active.push(r);
        }
    }
    let silence_thresh = if active.is_empty() {
        0.004
    } else {
        active.sort_by(|a, b| a.total_cmp(b));
        let speech_rms = active[(active.len() * 3) / 4];
        (speech_rms * 0.22).clamp(0.0025, 0.015)
    };

    let needed = (pause_ms / 20).max(2) as usize;
    let start_frame = (min_len / frame_len).saturating_sub(needed);
    let mut run = 0usize;
    let mut best_pause: Option<usize> = None;
    for (idx, &r) in frame_rms.iter().enumerate().skip(start_frame) {
        if r <= silence_thresh {
            run += 1;
            if run == needed {
                // Split near the middle of the detected silence so boundary words stay intact.
                let mid_frame = idx + 1 - needed / 2;
                let split = (mid_frame * frame_len).min(samples.len());
                if split >= min_len / 2 {
                    best_pause = Some(split);
                    break;
                }
            }
        } else {
            run = 0;
        }
    }
    if best_pause.is_some() {
        return best_pause;
    }

    if samples.len() >= max_len {
        let window_frames = 6usize.min(n_frames); // 120 ms
        let search_from = ((max_len.saturating_sub(rate as usize * 4)) / frame_len)
            .min(n_frames.saturating_sub(window_frames));
        let search_to = (max_len / frame_len)
            .min(n_frames)
            .saturating_sub(window_frames);
        let mut best_idx = search_to;
        let mut best_energy = f32::INFINITY;
        for i in search_from..=search_to {
            let e: f32 = frame_rms[i..i + window_frames].iter().sum();
            if e < best_energy {
                best_energy = e;
                best_idx = i;
            }
        }
        let split = ((best_idx + window_frames / 2) * frame_len).min(samples.len());
        if split > 0 {
            return Some(split);
        }
    }

    None
}

fn pick_device(host: &cpal::Host, wanted: &str) -> Result<cpal::Device> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| anyhow!("no default input device (is a microphone connected?)"));
    }
    let needle = wanted.to_ascii_lowercase();
    let devices = host.input_devices().context("enumerating input devices")?;
    for dev in devices {
        if let Ok(name) = dev.name() {
            if name.to_ascii_lowercase().contains(&needle) {
                return Ok(dev);
            }
        }
    }
    bail!("no input device matching '{wanted}'");
}

/// Stores a smoothed absolute peak into the shared atomic so the dashboard waveform
/// can follow the microphone without locking the sample buffer.
fn publish_level(level: &Arc<AtomicU32>, peak: f32) {
    let prev = f32::from_bits(level.load(Ordering::Relaxed));
    let smoothed = if peak > prev { peak } else { prev * 0.82 };
    level.store(smoothed.to_bits(), Ordering::Relaxed);
}

pub fn start(cfg: &AudioConfig, level: Arc<AtomicU32>) -> Result<Recording> {
    start_inner(cfg, level, false).map(|(rec, _)| rec)
}

/// Starts microphone capture plus best-effort WASAPI system-output loopback (for meetings so
/// remote participants on speakers/headphones are also transcribed). Falls back cleanly to
/// mic-only if an output loopback stream cannot be opened. Returns `(Recording, loopback_active)`.
pub fn start_with_loopback(cfg: &AudioConfig, level: Arc<AtomicU32>) -> Result<(Recording, bool)> {
    start_inner(cfg, level, true)
}

trait MonoSample: Copy + Send + 'static {
    fn to_f32_norm(self) -> f32;
}

impl MonoSample for f32 {
    #[inline]
    fn to_f32_norm(self) -> f32 {
        self
    }
}

impl MonoSample for i16 {
    #[inline]
    fn to_f32_norm(self) -> f32 {
        self as f32 / 32768.0
    }
}

impl MonoSample for u16 {
    #[inline]
    fn to_f32_norm(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}

fn push_mono_frames<T: MonoSample>(
    data: &[T],
    channels: usize,
    rate: u32,
    max_mono: usize,
    cap: &Arc<Mutex<Vec<f32>>>,
    lvl: &Arc<AtomicU32>,
    tot: &Arc<AtomicUsize>,
    loopback_clock: Option<Instant>,
) {
    let mut already = tot.load(Ordering::Relaxed);
    if already >= max_mono {
        return;
    }
    let mut buf = match cap.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };

    // WASAPI loopback pauses callbacks during silence; pad silence gaps so loopback stays
    // time-aligned with microphone chunks.
    if let Some(t0) = loopback_clock {
        let frames = data.len() / channels.max(1);
        let expected_end = ((t0.elapsed().as_secs_f64() * rate as f64) as usize).min(max_mono);
        let expected_start = expected_end.saturating_sub(frames);
        if expected_start > already + (rate as usize / 50) {
            let pad = (expected_start - already).min(max_mono - already);
            let new_len = buf.len() + pad;
            buf.resize(new_len, 0.0);
            already = tot.fetch_add(pad, Ordering::Relaxed) + pad;
            if already >= max_mono {
                return;
            }
        }
    }

    let room = max_mono - already;
    let inv = 1.0 / channels as f32;
    let mut peak = 0.0f32;
    let mut pushed = 0usize;
    for frame in data.chunks_exact(channels).take(room) {
        let mut sum = 0.0f32;
        for &v in frame {
            sum += v.to_f32_norm();
        }
        let m = sum * inv;
        if m.abs() > peak {
            peak = m.abs();
        }
        buf.push(m);
        pushed += 1;
    }
    tot.fetch_add(pushed, Ordering::Relaxed);
    if loopback_clock.is_some() {
        // Only boost the shared meter so remote voices show up without damping mic peaks.
        let prev = f32::from_bits(lvl.load(Ordering::Relaxed));
        if peak > prev {
            lvl.store(peak.to_bits(), Ordering::Relaxed);
        }
    } else {
        publish_level(lvl, peak);
    }
}

fn open_mono_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    max_mono: usize,
    samples: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    total_captured: Arc<AtomicUsize>,
    loopback_clock: Option<Instant>,
) -> Result<(cpal::Stream, u32)> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    if channels == 0 || rate == 0 {
        bail!("device reported an invalid audio format");
    }
    let err_fn = |e| eprintln!("audio stream error: {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                push_mono_frames(data, channels, rate, max_mono, &samples, &level, &total_captured, loopback_clock);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                push_mono_frames(data, channels, rate, max_mono, &samples, &level, &total_captured, loopback_clock);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _: &cpal::InputCallbackInfo| {
                push_mono_frames(data, channels, rate, max_mono, &samples, &level, &total_captured, loopback_clock);
            },
            err_fn,
            None,
        ),
        other => bail!("unsupported input sample format {other:?}"),
    }
    .context("opening input stream")?;

    stream.play().context("starting input stream")?;
    Ok((stream, rate))
}

fn start_loopback(
    host: &cpal::Host,
    max_seconds: u32,
    level: Arc<AtomicU32>,
) -> Result<LoopbackCapture> {
    #[cfg(windows)]
    let (out_dev, supported) = {
        let dev = host
            .default_output_device()
            .ok_or_else(|| anyhow!("no default output device for loopback"))?;
        let cfg = dev
            .default_output_config()
            .context("reading default output config")?;
        (dev, cfg)
    };
    #[cfg(target_os = "linux")]
    let (out_dev, supported) = {
        // PipeWire/PulseAudio expose output monitor streams as capture inputs named "...monitor".
        let sink_hint = std::process::Command::new("pactl")
            .arg("get-default-sink")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| format!("{}.monitor", String::from_utf8_lossy(&o.stdout).trim().to_ascii_lowercase()));
        let mut fallback: Option<cpal::Device> = None;
        let mut exact: Option<cpal::Device> = None;
        if let Ok(devs) = host.input_devices() {
            for dev in devs {
                if let Ok(name) = dev.name() {
                    let lower = name.to_ascii_lowercase();
                    if let Some(ref hint) = sink_hint {
                        if lower == *hint || lower.contains(hint.as_str()) {
                            exact = Some(dev);
                            break;
                        }
                    }
                    if lower.contains("monitor") && fallback.is_none() {
                        fallback = Some(dev);
                    }
                }
            }
        }
        let dev = exact
            .or(fallback)
            .ok_or_else(|| anyhow!("no PipeWire/Pulse monitor device found for loopback"))?;
        let cfg = dev
            .default_input_config()
            .context("reading loopback monitor config")?;
        (dev, cfg)
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let (out_dev, supported): (cpal::Device, cpal::SupportedStreamConfig) = {
        let _ = (host, max_seconds, level);
        bail!("system loopback is only supported on Windows and Linux");
    };
    let rate = supported.sample_rate().0;
    let max_mono = rate.max(1) as usize * max_seconds.max(1) as usize;
    let samples = Arc::new(Mutex::new(Vec::with_capacity(rate.max(1) as usize * 8)));
    let total = Arc::new(AtomicUsize::new(0));
    let (stream, actual_rate) = open_mono_stream(
        &out_dev,
        supported,
        max_mono,
        samples.clone(),
        level,
        total,
        Some(Instant::now()),
    )?;
    Ok(LoopbackCapture {
        stream,
        samples,
        rate: actual_rate,
    })
}

fn start_inner(
    cfg: &AudioConfig,
    level: Arc<AtomicU32>,
    with_loopback: bool,
) -> Result<(Recording, bool)> {
    let host = cpal::default_host();
    let device = pick_device(&host, &cfg.device)?;
    let supported = device
        .default_input_config()
        .context("reading default input config")?;
    let rate = supported.sample_rate().0;
    let max_mono = rate.max(1) as usize * cfg.max_seconds.max(1) as usize;
    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate.max(1) as usize * 8)));
    let total_captured = Arc::new(AtomicUsize::new(0));
    level.store(0.0f32.to_bits(), Ordering::Relaxed);

    let (stream, actual_rate) = open_mono_stream(
        &device,
        supported,
        max_mono,
        samples.clone(),
        level.clone(),
        total_captured.clone(),
        None,
    )?;

    let loopback = if with_loopback {
        match start_loopback(&host, cfg.max_seconds, level.clone()) {
            Ok(lb) => Some(lb),
            Err(err) => {
                eprintln!("loopback unavailable (mic-only): {err:#}");
                None
            }
        }
    } else {
        None
    };
    let loopback_active = loopback.is_some();

    Ok((
        Recording {
            stream,
            samples,
            rate: actual_rate,
            level,
            total_captured,
            loopback,
            stream_prev: Mutex::new(Vec::new()),
        },
        loopback_active,
    ))
}

/// Mixes microphone and system-loopback 16 kHz mono buffers cleanly into `[-1.0, 1.0]`.
pub fn mix_mono_16k(mic: &[f32], loopback: &[f32]) -> Vec<f32> {
    let len = mic.len().max(loopback.len());
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let m = mic.get(i).copied().unwrap_or(0.0);
        let l = loopback.get(i).copied().unwrap_or(0.0);
        out.push((m + l).clamp(-1.0, 1.0));
    }
    out
}

/// Applies bounded automatic gain with soft peak limiting for quiet whispering clips.
pub fn boost_quiet_audio(samples: &mut [f32]) {
    let cur = rms(samples);
    if cur <= 0.00015 || cur >= 0.06 {
        return;
    }
    let gain = (0.075 / cur).clamp(1.0, 10.0);
    for s in samples.iter_mut() {
        let v = *s * gain;
        let mag = v.abs();
        *s = if mag <= 0.85 {
            v
        } else {
            v.signum() * (0.85 + 0.13 * ((mag - 0.85) / (0.15 + mag - 0.85)))
        };
    }
}

/// Runs pure-Rust RNNoise (`nnnoiseless`) denoising over 16 kHz mono audio in-place.
/// Prepends 5 silent warm-up frames so RNNoise's RNN state never attenuates word onsets.
pub fn denoise_16k(samples: &mut [f32]) {
    if samples.len() < 160 {
        return;
    }
    const FRAME: usize = 480; // nnnoiseless native 48 kHz 10 ms frame
    const WARMUP_FRAMES: usize = 5; // 50 ms guard so opening consonants ('s', 'f', 't') stay intact
    let n = samples.len();
    let up_len = n * 3;
    let mut up = Vec::with_capacity(WARMUP_FRAMES * FRAME + up_len + FRAME);
    up.resize(WARMUP_FRAMES * FRAME, 0.0);
    for i in 0..n {
        let a = samples[i] * 32768.0;
        let b = samples.get(i + 1).copied().unwrap_or(samples[i]) * 32768.0;
        up.push(a);
        up.push(a + (b - a) * (1.0 / 3.0));
        up.push(a + (b - a) * (2.0 / 3.0));
    }
    let rem = up.len() % FRAME;
    if rem != 0 {
        up.resize(up.len() + (FRAME - rem), 0.0);
    }

    let mut state = nnnoiseless::DenoiseState::new();
    let mut out_frame = [0.0f32; FRAME];
    let mut filtered = Vec::with_capacity(up_len + FRAME);
    for (idx, chunk) in up.chunks_exact(FRAME).enumerate() {
        state.process_frame(&mut out_frame, chunk);
        if idx >= WARMUP_FRAMES {
            filtered.extend_from_slice(&out_frame);
        }
    }

    let inv = 1.0 / (3.0 * 32768.0);
    for (i, dst) in samples.iter_mut().enumerate() {
        let j = i * 3;
        let avg = (filtered[j] + filtered[j + 1] + filtered[j + 2]) * inv;
        *dst = avg.clamp(-1.0, 1.0);
    }
}

/// Trims leading and trailing dead silence while preserving a 250 ms onset/tail margin.
/// Shrinks whisper's `audio_ctx` on short voice commands and prevents trailing hallucinations.
pub fn trim_silence_16k(samples: &[f32], min_rms: f32) -> Vec<f32> {
    if samples.len() <= TARGET_RATE as usize / 2 {
        return samples.to_vec();
    }
    const STEP: usize = 320; // 20 ms at 16 kHz
    const PAD: usize = 4000; // 250 ms guard on each side so soft consonants stay crisp
    let thresh = (min_rms * 1.4).max(0.001);
    let mut first_active = None;
    let mut last_active = 0usize;
    for (idx, frame) in samples.chunks(STEP).enumerate() {
        if rms(frame) >= thresh {
            if first_active.is_none() {
                first_active = Some(idx * STEP);
            }
            last_active = ((idx + 1) * STEP).min(samples.len());
        }
    }
    let Some(start) = first_active else {
        return samples.to_vec();
    };
    let from = start.saturating_sub(PAD);
    let to = (last_active + PAD).min(samples.len());
    if to <= from || (to - from) < (TARGET_RATE as usize / 4) {
        return samples.to_vec();
    }
    samples[from..to].to_vec()
}

const LANCZOS_LOBES: f64 = 3.0;

fn lanczos_margin(rate: u32) -> usize {
    if rate == TARGET_RATE || rate == 0 {
        return 0;
    }
    let filter_scale = (rate as f64 / TARGET_RATE as f64).max(1.0);
    (LANCZOS_LOBES * filter_scale).ceil() as usize + 1
}

/// Drains complete 10 ms capture frames from `samples` once `min_ms` + lookahead margin
/// is buffered, preserving capacity and `Lanczos-3` continuity across consecutive calls.
fn drain_aligned_raw(
    samples: &mut Vec<f32>,
    rate: u32,
    min_ms: usize,
    reserve_tail: usize,
) -> Option<Vec<f32>> {
    let min_samples = ((rate as usize) * min_ms.max(10)) / 1000;
    if samples.len() < min_samples.max(1) + reserve_tail {
        return None;
    }
    let step = (rate as usize / 100).max(1);
    let avail = samples.len() - reserve_tail;
    let take_len = (avail / step) * step;
    if take_len == 0 {
        return None;
    }
    Some(samples.drain(..take_len).collect())
}

fn drain_incremental_window_16k(
    samples: &mut Vec<f32>,
    prev: &mut Vec<f32>,
    rate: u32,
    min_ms: usize,
) -> Option<Vec<f32>> {
    if rate == TARGET_RATE {
        return drain_aligned_raw(samples, rate, min_ms, 0);
    }
    let margin = lanczos_margin(rate);
    let chunk = drain_aligned_raw(samples, rate, min_ms, margin)?;
    let lookahead_len = margin.min(samples.len());
    let mut window = Vec::with_capacity(prev.len() + chunk.len() + lookahead_len);
    window.extend_from_slice(prev);
    window.extend_from_slice(&chunk);
    window.extend_from_slice(&samples[..lookahead_len]);

    let ratio = rate as f64 / TARGET_RATE as f64;
    let out_len = ((chunk.len() as f64) / ratio).floor() as usize;
    let out = resample_window_to_16k(&window, rate, prev.len(), out_len);

    // Update lookback history to the last `margin` raw samples processed so far.
    let history_src_len = prev.len() + chunk.len();
    let keep = margin.min(history_src_len);
    let new_prev = window[history_src_len - keep..history_src_len].to_vec();
    *prev = new_prev;
    Some(out)
}

fn resample_tail_with_prev(prev: &[f32], data: &[f32], rate: u32) -> Vec<f32> {
    if rate == TARGET_RATE {
        return data.to_vec();
    }
    if data.is_empty() {
        return Vec::new();
    }
    let mut window = Vec::with_capacity(prev.len() + data.len());
    window.extend_from_slice(prev);
    window.extend_from_slice(data);
    let ratio = rate as f64 / TARGET_RATE as f64;
    let out_len = ((data.len() as f64) / ratio).floor() as usize;
    resample_window_to_16k(&window, rate, prev.len(), out_len)
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

fn resample_window_to_16k(
    window: &[f32],
    from: u32,
    start_in_window: usize,
    out_len: usize,
) -> Vec<f32> {
    if window.is_empty() || out_len == 0 {
        return Vec::new();
    }
    let ratio = from as f64 / TARGET_RATE as f64;
    let filter_scale = ratio.max(1.0);
    let radius = LANCZOS_LOBES * filter_scale;
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let pos = start_in_window as f64 + (i as f64 * ratio);
        let lo = (pos - radius).ceil().max(0.0) as isize;
        let hi = (pos + radius).floor().min((window.len() - 1) as f64) as isize;
        let mut acc = 0.0f64;
        let mut wsum = 0.0f64;
        for j in lo..=hi {
            let d = (j as f64 - pos) / filter_scale;
            if d.abs() < LANCZOS_LOBES {
                let w = sinc(d) * sinc(d / LANCZOS_LOBES);
                acc += window[j as usize] as f64 * w;
                wsum += w;
            }
        }
        out.push(if wsum.abs() > 1e-12 {
            (acc / wsum) as f32
        } else {
            0.0
        });
    }
    out
}

/// Normalized Lanczos-3 windowed-sinc resampler to 16 kHz mono.
/// Preserves consonant clarity (3–7.5 kHz) far better than a box average with minimal CPU cost.
pub fn resample_to_16k(input: &[f32], from: u32) -> Vec<f32> {
    if from == TARGET_RATE || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / TARGET_RATE as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    resample_window_to_16k(input, from, 0, out_len)
}

/// Lists available input device names (first one is usually the system default).
pub fn list_input_devices() -> Result<Vec<String>> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    let devices = host.input_devices().context("enumerating input devices")?;
    for dev in devices {
        if let Ok(name) = dev.name() {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    Ok(out)
}

/// Friendly name of the system default input device (for the Settings "Audio" card).
pub fn default_input_device_name() -> Option<String> {
    cpal::default_host().default_input_device().and_then(|d| d.name().ok())
}

/// Decodes an audio/video file (`.wav`, `.mp3`, `.m4a`, `.mp4`, `.ogg`, `.flac`, `.aac`, `.mkv`,
/// `.webm`) into 16 kHz mono f32 via native `hound` / `symphonia` (with `ffmpeg` fallback).
pub fn load_wav_as_16k_mono(path: &std::path::Path) -> Result<Vec<f32>> {
    let is_wav = path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("wav"))
        .unwrap_or(false);
    if is_wav {
        if let Ok(samples) = load_wav_hound(path) {
            return Ok(samples);
        }
    }
    if let Ok(samples) = load_via_symphonia(path) {
        return Ok(samples);
    }
    if let Ok(samples) = load_via_ffmpeg(path) {
        return Ok(samples);
    }
    if is_wav {
        load_wav_hound(path)
    } else {
        bail!(
            "unsupported audio/video file {} (native: wav/mp3/m4a/mp4/aac/ogg/flac/mkv; install ffmpeg on PATH for webm/opus)",
            path.display()
        )
    }
}

fn load_wav_hound(path: &std::path::Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
        (hound::SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|s| s.map(|v| v as f32 / 32768.0))
            .collect::<Result<Vec<_>, _>>()?,
        (hound::SampleFormat::Int, 32) => reader
            .samples::<i32>()
            .map(|s| s.map(|v| v as f32 / 2_147_483_648.0))
            .collect::<Result<Vec<_>, _>>()?,
        (fmt, bits) => bail!("unsupported WAV format {fmt:?} {bits}-bit (use 16-bit PCM or 32-bit float)"),
    };
    let mono: Vec<f32> = raw
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    Ok(resample_to_16k(&mono, spec.sample_rate))
}

fn load_via_symphonia(path: &std::path::Path) -> Result<Vec<f32>> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .context("probing media format")?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| anyhow::anyhow!("no audio track found"))?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let mut sample_rate = codec_params.sample_rate.unwrap_or(TARGET_RATE);
    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .context("unsupported audio codec")?;

    let mut mono = Vec::new();
    let mut sbuf: Option<SampleBuffer<f32>> = None;
    let mut sbuf_spec = None;

    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                sample_rate = spec.rate;
                let ch = spec.channels.count().max(1);
                let cap = decoded.capacity() as u64;
                if sbuf.as_ref().map(|b| b.capacity() < cap as usize).unwrap_or(true)
                    || sbuf_spec != Some(spec)
                {
                    sbuf = Some(SampleBuffer::<f32>::new(cap, spec));
                    sbuf_spec = Some(spec);
                }
                if let Some(buf) = sbuf.as_mut() {
                    buf.copy_interleaved_ref(decoded);
                    for frame in buf.samples().chunks_exact(ch) {
                        mono.push(frame.iter().sum::<f32>() / ch as f32);
                    }
                }
            }
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }
    if mono.is_empty() {
        bail!("no audio samples decoded");
    }
    Ok(resample_to_16k(&mono, sample_rate))
}

fn load_via_ffmpeg(path: &std::path::Path) -> Result<Vec<f32>> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-v", "error", "-i"])
        .arg(path)
        .args(["-ac", "1", "-ar", "16000", "-f", "f32le", "-"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().context("spawning ffmpeg")?;
    if !out.status.success() || out.stdout.len() < 4 {
        bail!("ffmpeg failed to decode audio");
    }
    let samples: Vec<f32> = out
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    Ok(samples)
}

/// Root-mean-square level, used to skip silent clips before spending CPU on whisper.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_to_16k_length() {
        let input = vec![0.5f32; 4800];
        let out = resample_to_16k(&input, 48_000);
        assert!((out.len() as i32 - 1600).abs() <= 2);
        assert!(out.iter().all(|&s| (s - 0.5).abs() < 1e-3));
    }

    #[test]
    fn keeps_same_rate() {
        let input = vec![0.1f32; 100];
        assert_eq!(resample_to_16k(&input, 16_000).len(), 100);
    }

    #[test]
    fn rms_of_silence_is_zero() {
        assert_eq!(rms(&vec![0.0; 100]), 0.0);
    }

    #[test]
    fn chunk_split_waits_for_min_secs() {
        let rate = 16_000;
        let short = vec![0.0; rate * 5];
        assert_eq!(find_chunk_split(&short, rate as u32, 10.0, 24.0, 440), None);
    }

    #[test]
    fn chunk_split_prefers_pause_over_max_cap() {
        let rate = 16_000;
        let mut buf = vec![0.1f32; rate * 12];
        // 600 ms silence from 10.5s..11.1s
        for s in &mut buf[(rate * 10 + rate / 2)..(rate * 11 + rate / 10)] {
            *s = 0.0;
        }
        let split = find_chunk_split(&buf, rate as u32, 10.0, 24.0, 440).unwrap();
        assert!(split >= rate * 10 + rate / 2 && split <= rate * 11 + rate / 10);
    }

    #[test]
    fn chunk_split_caps_continuous_speech() {
        let rate = 16_000;
        let buf = vec![0.1f32; rate * 24];
        let split = find_chunk_split(&buf, rate as u32, 10.0, 24.0, 440).unwrap();
        assert!(split >= rate * 20 && split <= rate * 24);
    }

    #[test]
    fn mixes_mic_and_loopback_safely() {
        let mic = vec![0.4, -0.6, 0.2];
        let lb = vec![0.5, -0.6, 0.1, 0.3];
        let mixed = mix_mono_16k(&mic, &lb);
        assert_eq!(mixed.len(), 4);
        assert!((mixed[0] - 0.9).abs() < 1e-5);
        assert_eq!(mixed[1], -1.0);
        assert!((mixed[2] - 0.3).abs() < 1e-5);
        assert!((mixed[3] - 0.3).abs() < 1e-5);
    }

    #[test]
    fn boosts_quiet_whisper_without_clipping() {
        let mut quiet = vec![0.004f32, -0.004f32, 0.008f32, -0.008f32];
        let before = rms(&quiet);
        boost_quiet_audio(&mut quiet);
        let after = rms(&quiet);
        assert!(after > before * 5.0);
        assert!(quiet.iter().all(|s| s.abs() < 0.99));
    }

    #[test]
    fn denoise_16k_preserves_length_and_speech_energy() {
        let mut buf: Vec<f32> = (0..1600)
            .map(|i| 0.25 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16000.0).sin())
            .collect();
        denoise_16k(&mut buf);
        assert_eq!(buf.len(), 1600);
        assert!(rms(&buf) > 0.05);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn trim_silence_16k_cuts_dead_margins() {
        let mut audio = vec![0.0f32; 16_000 * 3];
        for s in &mut audio[16_000..16_000 + 8_000] {
            *s = 0.2;
        }
        let trimmed = trim_silence_16k(&audio, 0.0008);
        assert!(trimmed.len() <= 16_000 + 320);
        assert!(trimmed.len() >= 8_000);
        assert!(trimmed.len() < audio.len() / 2);
    }

    #[test]
    fn drain_aligned_raw_preserves_capacity_and_step_alignment() {
        let mut buf = Vec::with_capacity(4096);
        buf.resize(1500, 0.25);
        // 80 ms at 48 kHz = 3840 samples -> below threshold returns None.
        assert!(drain_aligned_raw(&mut buf, 48_000, 80, 0).is_none());
        assert_eq!(buf.len(), 1500);

        // 4000 samples at 48 kHz = eight 10 ms (480-sample) steps = 3840 drained, 160 remainder.
        buf.resize(4000, 0.5);
        let cap_before = buf.capacity();
        let drained = drain_aligned_raw(&mut buf, 48_000, 80, 0).unwrap();
        assert_eq!(drained.len(), 3840);
        assert_eq!(buf.len(), 160);
        assert!(buf.capacity() >= cap_before);
        assert_eq!(resample_to_16k(&drained, 48_000).len(), 1280);

        // 44.1 kHz 10 ms step = 441 raw -> 160 16 kHz samples cleanly.
        let mut buf44 = vec![0.1; 4000];
        let drained44 = drain_aligned_raw(&mut buf44, 44_100, 80, 0).unwrap();
        assert_eq!(drained44.len(), 441 * 9);
        assert_eq!(buf44.len(), 4000 - 441 * 9);
        assert_eq!(resample_to_16k(&drained44, 44_100).len(), 160 * 9);
    }

    #[test]
    fn incremental_lanczos3_matches_continuous_resampling_without_seam() {
        let full: Vec<f32> = (0..14_400)
            .map(|i| (2.0 * std::f32::consts::PI * 2200.0 * i as f32 / 48_000.0).sin())
            .collect();
        let expected = resample_to_16k(&full, 48_000);

        let mut raw_stream = Vec::new();
        let mut prev = Vec::new();
        let mut got = Vec::new();
        for piece in full.chunks(1920) {
            raw_stream.extend_from_slice(piece);
            if let Some(chunk16k) = drain_incremental_window_16k(&mut raw_stream, &mut prev, 48_000, 80) {
                got.extend_from_slice(&chunk16k);
            }
        }
        got.extend_from_slice(&resample_tail_with_prev(&prev, &raw_stream, 48_000));

        assert_eq!(got.len(), expected.len());
        let max_diff = got
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-5, "chunked vs continuous differed by {max_diff}");
    }

    #[test]
    fn lanczos3_resampler_preserves_high_frequency_consonants() {
        // 5 kHz tone at 48 kHz downsampled to 16 kHz must retain clear energy (unlike heavy box-blurring).
        let input: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 5000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let out = resample_to_16k(&input, 48_000);
        assert_eq!(out.len(), 1600);
        assert!(rms(&out) > 0.65);
    }
}
