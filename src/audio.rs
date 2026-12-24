//! Microphone capture: lazily opens the input device when recording starts,
//! downmixes to mono in the audio callback, and resamples to 16 kHz mono
//! (what whisper wants) only once the clip is finished.

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::AudioConfig;

pub const TARGET_RATE: u32 = 16_000;

pub struct Recording {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    level: Arc<AtomicU32>,
    total_captured: Arc<AtomicUsize>,
}

impl Recording {
    pub fn total_secs(&self) -> f32 {
        self.total_captured.load(Ordering::Relaxed) as f32 / self.rate.max(1) as f32
    }

    /// Drains a completed speech chunk when a natural pause (or `max_secs` cap) is reached.
    /// Returns `(mono samples at device rate, device rate)`.
    pub fn drain_chunk_if_ready(
        &self,
        min_secs: f32,
        max_secs: f32,
        pause_ms: u32,
    ) -> Option<(Vec<f32>, u32)> {
        let mut guard = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        let split = find_chunk_split(&guard, self.rate, min_secs, max_secs, pause_ms)?;
        let chunk: Vec<f32> = guard.drain(..split).collect();
        Some((chunk, self.rate))
    }

    /// Stops capture and returns (remaining mono samples at device rate, device rate).
    pub fn stop(self) -> (Vec<f32>, u32) {
        let Recording {
            stream,
            samples,
            rate,
            level,
            ..
        } = self;
        drop(stream);
        level.store(0.0f32.to_bits(), Ordering::Relaxed);
        let mut guard = samples.lock().unwrap_or_else(|e| e.into_inner());
        let data = std::mem::take(&mut *guard);
        (data, rate)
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
    let host = cpal::default_host();
    let device = pick_device(&host, &cfg.device)?;
    let supported = device
        .default_input_config()
        .context("reading default input config")?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    if channels == 0 || rate == 0 {
        bail!("device reported an invalid audio format");
    }

    let max_mono = rate as usize * cfg.max_seconds.max(1) as usize;
    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 8)));
    let total_captured = Arc::new(AtomicUsize::new(0));
    let err_fn = |e| eprintln!("audio stream error: {e}");
    level.store(0.0f32.to_bits(), Ordering::Relaxed);

    let stream = match format {
        cpal::SampleFormat::F32 => {
            let cap = samples.clone();
            let lvl = level.clone();
            let tot = total_captured.clone();
            device.build_input_stream(
                &config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let already = tot.load(Ordering::Relaxed);
                    if already >= max_mono {
                        return;
                    }
                    let room = max_mono - already;
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    let inv = 1.0 / channels as f32;
                    let mut peak = 0.0f32;
                    let mut pushed = 0usize;
                    for frame in data.chunks_exact(channels).take(room) {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        buf.push(m);
                        pushed += 1;
                    }
                    tot.fetch_add(pushed, Ordering::Relaxed);
                    publish_level(&lvl, peak);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let cap = samples.clone();
            let lvl = level.clone();
            let tot = total_captured.clone();
            device.build_input_stream(
                &config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    let already = tot.load(Ordering::Relaxed);
                    if already >= max_mono {
                        return;
                    }
                    let room = max_mono - already;
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    let inv = 1.0 / (channels as f32 * 32768.0);
                    let mut peak = 0.0f32;
                    let mut pushed = 0usize;
                    for frame in data.chunks_exact(channels).take(room) {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v as f32;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        buf.push(m);
                        pushed += 1;
                    }
                    tot.fetch_add(pushed, Ordering::Relaxed);
                    publish_level(&lvl, peak);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let cap = samples.clone();
            let lvl = level.clone();
            let tot = total_captured.clone();
            device.build_input_stream(
                &config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    let already = tot.load(Ordering::Relaxed);
                    if already >= max_mono {
                        return;
                    }
                    let room = max_mono - already;
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    let inv = 1.0 / (channels as f32 * 32768.0);
                    let mut peak = 0.0f32;
                    let mut pushed = 0usize;
                    for frame in data.chunks_exact(channels).take(room) {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v as f32 - 32768.0;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        buf.push(m);
                        pushed += 1;
                    }
                    tot.fetch_add(pushed, Ordering::Relaxed);
                    publish_level(&lvl, peak);
                },
                err_fn,
                None,
            )
        }
        other => bail!("unsupported input sample format {other:?}"),
    }
    .context("opening input stream")?;

    stream.play().context("starting input stream")?;

    Ok(Recording {
        stream,
        samples,
        rate,
        level,
        total_captured,
    })
}

/// Cheap box-filter + linear interpolation resampler to 16 kHz mono.
/// Good enough for speech; swap for `rubato` if you ever want studio quality.
pub fn resample_to_16k(input: &[f32], from: u32) -> Vec<f32> {
    if from == TARGET_RATE || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / TARGET_RATE as f64;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    let half = ratio / 2.0;
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        // Box average around `pos` acts as a crude anti-alias low-pass.
        let start = ((pos - half).floor().max(0.0)) as usize;
        let end = (((pos + half).ceil()) as usize + 1).min(input.len());
        let mut sum = 0.0f32;
        let mut n = 0usize;
        for &v in &input[start..end] {
            sum += v;
            n += 1;
        }
        out.push(if n > 0 { sum / n as f32 } else { 0.0 });
    }
    out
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

/// Reads a WAV file (any rate / channel count, 16-bit or 32-bit PCM / 32-bit float) as 16 kHz mono f32.
/// Used by `grim --file <wav>` to test the engine without a microphone and to replay benchmark clips.
pub fn load_wav_as_16k_mono(path: &std::path::Path) -> Result<Vec<f32>> {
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
}
