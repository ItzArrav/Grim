//! Microphone capture: lazily opens the input device when recording starts,
//! downmixes to mono in the audio callback, and resamples to 16 kHz mono
//! (what whisper wants) only once the clip is finished.

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::AudioConfig;

pub const TARGET_RATE: u32 = 16_000;

pub struct Recording {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    level: Arc<AtomicU32>,
}

impl Recording {
    /// Stops capture and returns (mono samples at device rate, device rate).
    pub fn stop(self) -> (Vec<f32>, u32) {
        let Recording { stream, samples, rate, level } = self;
        drop(stream);
        level.store(0.0f32.to_bits(), Ordering::Relaxed);
        let mut guard = samples.lock().unwrap_or_else(|e| e.into_inner());
        let data = std::mem::take(&mut *guard);
        (data, rate)
    }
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
    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 4)));
    let err_fn = |e| eprintln!("audio stream error: {e}");
    level.store(0.0f32.to_bits(), Ordering::Relaxed);

    let stream = match format {
        cpal::SampleFormat::F32 => {
            let cap = samples.clone();
            let lvl = level.clone();
            device.build_input_stream(
                &config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    if buf.len() >= max_mono {
                        return;
                    }
                    let inv = 1.0 / channels as f32;
                    let mut peak = 0.0f32;
                    buf.extend(data.chunks_exact(channels).map(|frame| {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        m
                    }));
                    if buf.len() > max_mono {
                        buf.truncate(max_mono);
                    }
                    publish_level(&lvl, peak);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let cap = samples.clone();
            let lvl = level.clone();
            device.build_input_stream(
                &config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    if buf.len() >= max_mono {
                        return;
                    }
                    let inv = 1.0 / (channels as f32 * 32768.0);
                    let mut peak = 0.0f32;
                    buf.extend(data.chunks_exact(channels).map(|frame| {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v as f32;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        m
                    }));
                    if buf.len() > max_mono {
                        buf.truncate(max_mono);
                    }
                    publish_level(&lvl, peak);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let cap = samples.clone();
            let lvl = level.clone();
            device.build_input_stream(
                &config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    let mut buf = match cap.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    if buf.len() >= max_mono {
                        return;
                    }
                    let inv = 1.0 / (channels as f32 * 32768.0);
                    let mut peak = 0.0f32;
                    buf.extend(data.chunks_exact(channels).map(|frame| {
                        let mut sum = 0.0f32;
                        for &v in frame {
                            sum += v as f32 - 32768.0;
                        }
                        let m = sum * inv;
                        if m.abs() > peak {
                            peak = m.abs();
                        }
                        m
                    }));
                    if buf.len() > max_mono {
                        buf.truncate(max_mono);
                    }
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

    Ok(Recording { stream, samples, rate, level })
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
}
