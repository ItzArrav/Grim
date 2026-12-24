//! Floating ambient pill + edge aura overlay and soft start/stop audio cues.
//!
//! Uses a single click-through Win32 layered window (`UpdateLayeredWindow` + `WS_EX_NOACTIVATE`)
//! rendered via a lightweight pre-multiplied ARGB software buffer ONLY while active or fading
//! out. When idle, the window is hidden and the thread sleeps with 0% CPU and zero GDI bitmap
//! allocation.

use std::sync::{Arc, OnceLock};
use crossbeam_channel::{bounded, Sender};
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use std::sync::atomic::Ordering;
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crossbeam_channel::Receiver;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    GetTextExtentPoint32W, SelectObject, SetBkColor, SetBkMode, SetTextColor, TextOutW,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
#[cfg(windows)]
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
#[cfg(windows)]
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, ShowWindow,
    SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow, HTTRANSPARENT, MSG, PM_REMOVE,
    SPI_GETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[cfg(windows)]
use crate::state::{lock, Phase};
use crate::state::Shared;

const LOGICAL_W: f32 = 760.0;
const LOGICAL_H: f32 = 168.0;
const BAR_COUNT: usize = 10;

/// Pre-built static WAV buffers so `PlaySoundW(SND_ASYNC | SND_MEMORY)` always reads valid memory.
static START_CHIME: OnceLock<Vec<u8>> = OnceLock::new();
static STOP_CHIME: OnceLock<Vec<u8>> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VisualMode {
    Hidden,
    Recording,
    Meeting,
    Transcribing,
}

/// Builds a tiny 44.1 kHz mono 16-bit PCM WAV chime in memory.
pub fn build_chime_wav(f0: f32, f1: f32, dur_ms: u32, gain: f32) -> Vec<u8> {
    let rate = 44_100u32;
    let samples = ((rate as u64 * dur_ms as u64) / 1000).max(1) as usize;
    let data_bytes = (samples * 2) as u32;
    let riff_bytes = 36 + data_bytes;

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_bytes.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    let attack = (rate as f32 * 0.006).max(1.0);
    let mut phase = 0.0f32;
    for i in 0..samples {
        let t = i as f32 / samples as f32;
        let freq = f0 + (f1 - f0) * t;
        phase += 2.0 * std::f32::consts::PI * freq / rate as f32;
        let att_env = ((i as f32) / attack).min(1.0);
        let rel_env = (1.0 - t).powf(2.1);
        let sig = (phase.sin() * 0.8 + (phase * 2.0).sin() * 0.2) * att_env * rel_env * gain;
        let pcm = (sig.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    out
}

/// Plays the non-blocking start or stop cue when enabled.
pub fn play_cue(start: bool, enabled: bool) {
    if !enabled {
        return;
    }
    let wav = if start {
        START_CHIME.get_or_init(|| build_chime_wav(520.0, 740.0, 72, 0.22))
    } else {
        STOP_CHIME.get_or_init(|| build_chime_wav(660.0, 440.0, 68, 0.18))
    };
    #[cfg(windows)]
    // SAFETY: `wav` lives inside a static `OnceLock` for the remainder of the process.
    unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        let path = std::env::temp_dir().join(if start {
            "grim-cue-start.wav"
        } else {
            "grim-cue-stop.wav"
        });
        if !path.exists() {
            let _ = std::fs::write(&path, wav);
        }
        // Try PipeWire (`pw-play`), then Pulse (`paplay`), then ALSA (`aplay`) quietly.
        for bin in ["pw-play", "paplay", "aplay"] {
            if Command::new(bin)
                .arg(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                break;
            }
        }
    }
}

/// Launches the overlay thread and returns a wake sender used whenever phase/config changes.
pub fn spawn(shared: Arc<Shared>) -> Sender<()> {
    let (tx, rx) = bounded::<()>(8);
    #[cfg(windows)]
    {
        let _ = thread::Builder::new()
            .name("overlay".into())
            .spawn(move || run_overlay(shared, rx));
    }
    #[cfg(not(windows))]
    {
        let _ = (shared, rx);
    }
    tx
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        return HTTRANSPARENT as LRESULT;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(windows)]
struct DibSurface {
    hdc: HDC,
    bmp: HBITMAP,
    old_obj: *mut c_void,
    pixels: *mut u32,
    w: i32,
    h: i32,
}

#[cfg(windows)]
impl DibSurface {
    fn new(w: i32, h: i32) -> Option<Self> {
        // SAFETY: allocates a top-down 32-bit ARGB DIB section matched to a memory DC.
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            };
            let mut bits: *mut c_void = null_mut();
            let bmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                DeleteDC(hdc);
                return None;
            }
            let old_obj = SelectObject(hdc, bmp as _);
            Some(Self {
                hdc,
                bmp,
                old_obj,
                pixels: bits.cast(),
                w,
                h,
            })
        }
    }

    #[allow(dead_code)]
    fn as_slice(&self) -> &[u32] {
        // SAFETY: `pixels` points to `w * h` contiguous `u32` pixels owned until `Drop`.
        unsafe { std::slice::from_raw_parts(self.pixels, (self.w * self.h) as usize) }
    }

    fn as_slice_mut(&mut self) -> &mut [u32] {
        // SAFETY: `pixels` points to `w * h` contiguous `u32` pixels owned until `Drop`.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, (self.w * self.h) as usize) }
    }
}

#[cfg(windows)]
fn rasterize_partial_text(
    text: &str,
    scale: f32,
    surface: &mut Option<DibSurface>,
) -> Option<(usize, usize)> {
    let w_units = wide(text);
    let max_w = (250.0 * scale).round() as i32;
    let max_h = (28.0 * scale).round() as i32;
    let need_new = surface
        .as_ref()
        .map(|s| s.w != max_w || s.h != max_h)
        .unwrap_or(true);
    if need_new {
        *surface = DibSurface::new(max_w, max_h);
    }
    let surf = surface.as_mut()?;
    surf.as_slice_mut().fill(0);

    unsafe {
        let face = wide("Segoe UI");
        let fh = -(13.0 * scale).round() as i32;
        let font = CreateFontW(fh, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr());
        if font.is_null() {
            return None;
        }
        let old_font = SelectObject(surf.hdc, font as _);
        let len = (w_units.len().saturating_sub(1)) as i32;
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(surf.hdc, w_units.as_ptr(), len, &mut sz);
        SetBkColor(surf.hdc, 0x0000_0000);
        SetBkMode(surf.hdc, 1); // TRANSPARENT
        SetTextColor(surf.hdc, 0x00FF_FFFF);
        TextOutW(surf.hdc, 0, ((max_h - sz.cy) / 2).max(0), w_units.as_ptr(), len);
        SelectObject(surf.hdc, old_font);
        DeleteObject(font as _);
        Some(((sz.cx.clamp(1, max_w)) as usize, max_h as usize))
    }
}

/// Returns a crisp trailing word-bounded preview (`<= max_chars`) for the live pill.
pub fn tail_preview(s: &str, max_chars: usize) -> String {
    let trimmed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = trimmed.chars().count();
    if count <= max_chars || max_chars < 6 {
        return trimmed;
    }
    let skip = count - (max_chars - 3);
    let mut byte_idx = trimmed
        .char_indices()
        .nth(skip)
        .map(|(i, _)| i)
        .unwrap_or(0);
    if let Some(sp) = trimmed[byte_idx..].find(' ') {
        if sp < 10 {
            byte_idx += sp + 1;
        }
    }
    format!("...{}", &trimmed[byte_idx..])
}

#[cfg(windows)]
impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: restores the DC's original object and frees GDI handles.
        unsafe {
            if !self.old_obj.is_null() {
                SelectObject(self.hdc, self.old_obj);
            }
            if !self.bmp.is_null() {
                DeleteObject(self.bmp as _);
            }
            if !self.hdc.is_null() {
                DeleteDC(self.hdc);
            }
        }
    }
}

#[cfg(windows)]
fn current_work_area() -> (RECT, f32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };
    // SAFETY: plain Win32 queries for work area and system DPI.
    let dpi = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut rc as *mut RECT).cast(), 0);
        GetDpiForSystem().max(96)
    };
    (rc, dpi as f32 / 96.0)
}

#[cfg(windows)]
fn create_overlay_window() -> Option<HWND> {
    // SAFETY: registers a local window class and creates a click-through layered popup window.
    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = wide("GrimOverlayWindow");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let title = wide("Grim Overlay");
        let ex = WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(
            ex,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            100,
            100,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            None
        } else {
            Some(hwnd)
        }
    }
}

#[cfg(windows)]
fn pump_messages() {
    // SAFETY: drains queued messages for this thread's overlay window.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(windows)]
fn run_overlay(shared: Arc<Shared>, wake_rx: Receiver<()>) {
    let Some(hwnd) = create_overlay_window() else {
        eprintln!("[grim] overlay window creation failed");
        return;
    };

    let mut visible = false;
    let mut timer_active = false;
    let mut surface: Option<DibSurface> = None;
    let mut text_surface: Option<DibSurface> = None;
    let mut cached_key = (String::new(), 0i32);
    let mut cached_tw = 0usize;
    let mut cached_th = 0usize;
    let mut extra_w = 0.0f32;
    let mut reveal = 0.0f32;
    let mut smoothed_level = 0.0f32;
    let mut active_mode = VisualMode::Recording;
    let mut aura_rgb = aura_color(VisualMode::Recording);
    let mut bars = [0.16f32; BAR_COUNT];
    let t0 = Instant::now();
    let mut last_tick = Instant::now();

    loop {
        if !visible {
            if timer_active {
                // Restore default Windows timer resolution when idle so power impact stays zero.
                unsafe { timeEndPeriod(1) };
                timer_active = false;
            }
            // Sleep completely until something wakes us up (0% CPU at idle).
            if wake_rx.recv().is_err() {
                break;
            }
            while wake_rx.try_recv().is_ok() {}
            unsafe { timeBeginPeriod(1) };
            timer_active = true;
            last_tick = Instant::now();
        } else {
            let _ = wake_rx.recv_timeout(Duration::from_millis(8));
            while wake_rx.try_recv().is_ok() {}
            pump_messages();
        }

        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().clamp(0.001, 0.05);
        last_tick = now;

        let (enabled, whisper_mode) = {
            let cfg = lock(&shared.config);
            (cfg.overlay, cfg.audio.whisper_mode)
        };
        let phase_mode = if !enabled {
            VisualMode::Hidden
        } else {
            match &*lock(&shared.phase) {
                Phase::Idle => VisualMode::Hidden,
                Phase::Recording { .. } => VisualMode::Recording,
                Phase::Meeting { .. } => VisualMode::Meeting,
                Phase::Transcribing { .. } => VisualMode::Transcribing,
            }
        };

        if phase_mode != VisualMode::Hidden {
            active_mode = phase_mode;
            reveal = (reveal + dt / 0.20).min(1.0);
        } else {
            reveal = (reveal - dt / 0.28).max(0.0);
        }

        if reveal <= 0.001 && phase_mode == VisualMode::Hidden {
            if visible {
                // SAFETY: hides the overlay without stealing focus, then frees the DIB surfaces.
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
                surface = None;
                text_surface = None;
                cached_key.0.clear();
                extra_w = 0.0;
                visible = false;
            }
            smoothed_level = 0.0;
            bars = [0.16f32; BAR_COUNT];
            continue;
        }

        // Smoothly morph aura hue across Recording / Meeting / Transcribing transitions.
        let target_rgb = aura_color(active_mode);
        let color_mix = (dt * 9.0).min(1.0);
        for c in 0..3 {
            aura_rgb[c] += (target_rgb[c] - aura_rgb[c]) * color_mix;
        }

        let (wa, scale) = current_work_area();
        let w = ((LOGICAL_W * scale).round() as i32).max(200);
        let h = ((LOGICAL_H * scale).round() as i32).max(80);
        let x = wa.left + ((wa.right - wa.left) - w) / 2;
        let y = wa.bottom - h;

        let need_new = surface
            .as_ref()
            .map(|s| s.w != w || s.h != h)
            .unwrap_or(true);
        if need_new {
            surface = DibSurface::new(w, h);
        }
        let Some(surf) = surface.as_mut() else {
            continue;
        };

        let partial = if active_mode == VisualMode::Hidden {
            String::new()
        } else {
            let raw = lock(&shared.partial_text).clone();
            tail_preview(&raw, 38)
        };
        let dpi_key = (scale * 100.0).round() as i32;
        if partial.is_empty() {
            cached_key.0.clear();
            cached_tw = 0;
            cached_th = 0;
        } else if cached_key.0 != partial || cached_key.1 != dpi_key {
            cached_key = (partial.clone(), dpi_key);
            if let Some((tw, th)) = rasterize_partial_text(&partial, scale, &mut text_surface) {
                cached_tw = tw;
                cached_th = th;
            } else {
                cached_tw = 0;
                cached_th = 0;
            }
        }
        let target_extra = if cached_tw > 0 {
            ((cached_tw as f32 / scale) + 18.0).clamp(72.0, 260.0)
        } else {
            0.0
        };
        extra_w += (target_extra - extra_w) * (dt * 12.0).min(1.0);
        if extra_w < 0.25 && target_extra == 0.0 {
            extra_w = 0.0;
        }

        let raw_level = f32::from_bits(shared.level.load(Ordering::Relaxed));
        let sens = if whisper_mode { 14.0 } else { 4.5 };
        let target_lvl = if active_mode == VisualMode::Transcribing {
            0.28
        } else {
            (raw_level * sens).clamp(0.0, 1.0)
        };
        let rate = if target_lvl > smoothed_level { 16.0 } else { 6.5 };
        smoothed_level += (target_lvl - smoothed_level) * (dt * rate).min(1.0);

        let elapsed = t0.elapsed().as_secs_f32();
        update_bars(&mut bars, smoothed_level, active_mode, elapsed, dt);

        let strip = if cached_tw > 0 && extra_w > 18.0 {
            text_surface
                .as_mut()
                .map(|ts| (ts.as_slice(), ts.w as usize, cached_tw, cached_th))
        } else {
            None
        };

        render_frame_rgb(
            surf.as_slice_mut(),
            w as usize,
            h as usize,
            scale,
            reveal,
            reveal,
            active_mode,
            aura_rgb,
            smoothed_level,
            &bars,
            extra_w,
            strip,
        );

        // SAFETY: updates the layered window position and pre-multiplied ARGB bitmap cleanly.
        unsafe {
            let mut pt_dst = POINT { x, y };
            let mut sz = SIZE { cx: w, cy: h };
            let mut pt_src = POINT { x: 0, y: 0 };
            let mut blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &mut pt_dst,
                &mut sz,
                surf.hdc,
                &mut pt_src,
                COLORREF::default(),
                &mut blend,
                ULW_ALPHA,
            );
            if !visible {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                visible = true;
            }
        }
    }
    if timer_active {
        unsafe { timeEndPeriod(1) };
    }
}

fn aura_color(mode: VisualMode) -> [f32; 3] {
    match mode {
        VisualMode::Meeting => [0.93, 0.45, 0.49],      // warm rose-coral
        VisualMode::Transcribing => [0.55, 0.72, 0.98], // cool sky-indigo
        _ => [0.76, 0.56, 0.97],                        // soft lavender-violet
    }
}

#[cfg(windows)]
fn update_bars(
    bars: &mut [f32; BAR_COUNT],
    level: f32,
    mode: VisualMode,
    elapsed: f32,
    dt: f32,
) {
    let mid = (BAR_COUNT as f32 - 1.0) * 0.5;
    for (i, bar) in bars.iter_mut().enumerate() {
        let dist = ((i as f32 - mid).abs() / mid).clamp(0.0, 1.0);
        let bell = 1.0 - 0.52 * dist * dist;
        let target = if mode == VisualMode::Transcribing {
            let wave = ((elapsed * 5.2 - i as f32 * 0.58).sin() * 0.5 + 0.5).powf(1.5);
            0.20 + 0.52 * wave * (0.6 + 0.4 * bell)
        } else {
            let harmonic = 0.5
                + 0.5 * (elapsed * 6.8 - (i as f32 - mid).abs() * 0.65 + (i as f32) * 0.35).sin();
            let idle = 0.16 + 0.10 * bell * (0.85 + 0.15 * (elapsed * 2.4 + i as f32 * 0.4).sin());
            let voice = level * (0.42 + 0.58 * harmonic) * bell;
            (idle + voice * 0.84).clamp(0.14, 1.0)
        };
        let speed = if target > *bar { 22.0 } else { 9.5 };
        *bar += (target - *bar) * (dt * speed).min(1.0);
    }
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
fn ease_out_quint(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    let u2 = u * u;
    1.0 - u2 * u2 * u
}

#[inline]
fn blend_over(dst: &mut [f32; 4], r: f32, g: f32, b: f32, a: f32) {
    if a <= 0.0005 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = r * a + dst[0] * inv;
    dst[1] = g * a + dst[1] * inv;
    dst[2] = b * a + dst[2] * inv;
    dst[3] = a + dst[3] * inv;
}

/// Signed distance to an origin-centered rounded box.
#[inline]
fn sd_round_box(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let qx = px.abs() - (half_w - radius);
    let qy = py.abs() - (half_h - radius);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - radius
}

/// Renders one pre-multiplied BGRA frame into `buf` (`w * h` pixels).
#[allow(dead_code)]
pub fn render_frame(
    buf: &mut [u32],
    w: usize,
    h: usize,
    scale: f32,
    alpha: f32,
    slide_t: f32,
    mode: VisualMode,
    level: f32,
    bars: &[f32; BAR_COUNT],
) {
    render_frame_rgb(
        buf,
        w,
        h,
        scale,
        alpha,
        slide_t,
        mode,
        aura_color(mode),
        level,
        bars,
        0.0,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_frame_rgb(
    buf: &mut [u32],
    w: usize,
    h: usize,
    scale: f32,
    alpha: f32,
    slide_t: f32,
    mode: VisualMode,
    aura_rgb: [f32; 3],
    level: f32,
    bars: &[f32; BAR_COUNT],
    extra_w: f32,
    text_strip: Option<(&[u32], usize, usize, usize)>,
) {
    if buf.len() < w * h || w < 8 || h < 8 {
        return;
    }

    let oa = ease_out_cubic(alpha);
    let ease_pos = ease_out_quint(slide_t);
    let slide = (1.0 - ease_pos) * 16.0 * scale;
    let pill_scale = 0.90 + 0.10 * ease_pos;
    let cx = w as f32 * 0.5;

    let [ar, ag, ab] = aura_rgb;
    let aura_strength = (0.32 + 0.14 * level) * oa;

    let mut hx_buf = [0.0f32; 2048];
    let mut hx_vec: Vec<f32> = Vec::new();
    let hx: &mut [f32] = if w <= hx_buf.len() {
        &mut hx_buf[..w]
    } else {
        hx_vec.resize(w, 0.0);
        &mut hx_vec
    };
    for (xi, slot) in hx.iter_mut().enumerate() {
        let u = (xi as f32 - cx) / (w as f32 * 0.34);
        let gauss = (-u * u * 2.0).exp();
        let edge = (xi.min(w - 1 - xi) as f32 / (w as f32 * 0.10)).clamp(0.0, 1.0);
        *slot = gauss * edge * edge * (3.0 - 2.0 * edge);
    }

    let pill_w = (96.0 + extra_w) * scale * pill_scale;
    let pill_h = 44.0 * scale * pill_scale;
    let pill_hw = pill_w * 0.5;
    let pill_hh = pill_h * 0.5;
    let pill_r = pill_hh;
    let pill_cy = h as f32 - (22.0 * scale + 22.0 * scale) + slide;

    let shadow_pad = 16.0 * scale;
    let bx0 = ((cx - pill_hw - shadow_pad).floor() as isize).max(0) as usize;
    let bx1 = ((cx + pill_hw + shadow_pad).ceil() as isize).min(w as isize) as usize;
    let by0 = ((pill_cy - pill_hh - shadow_pad).floor() as isize).max(0) as usize;
    let by1 = ((pill_cy + pill_hh + shadow_pad + 4.0 * scale).ceil() as isize).min(h as isize) as usize;

    let bar_w = 2.4 * scale * pill_scale;
    let bar_step = 5.6 * scale * pill_scale;
    let bar_hw = bar_w * 0.5;
    let bar_r = bar_hw;
    let bars_cx = cx - extra_w * 0.5 * scale * pill_scale;
    let bar_span_start = bars_cx - (BAR_COUNT as f32 - 1.0) * 0.5 * bar_step;
    let bar_bloom = 0.40 + 0.60 * ease_pos;
    let text_x0 = (bars_cx + 36.0 * scale * pill_scale).round() as isize;
    let text_y0 = text_strip
        .map(|(_, _, _, th)| (pill_cy - th as f32 * 0.5).round() as isize)
        .unwrap_or(0);
    let text_alpha = ((extra_w - 16.0) / 36.0).clamp(0.0, 1.0);

    for y in 0..h {
        let dist_bottom = (h - 1 - y) as f32;
        let top_t = (y as f32 / (h as f32 * 0.18)).clamp(0.0, 1.0);
        let top_fade = top_t * top_t * (3.0 - 2.0 * top_t);
        let row_off = y * w;
        let in_pill_y = y >= by0 && y < by1;

        for x in 0..w {
            let h_env = hx[x];
            let max_h = (h as f32 * 0.85) * (0.28 + 0.72 * h_env);
            let vt = (dist_bottom / max_h.max(1.0)).clamp(0.0, 1.0);
            let vy = (1.0 - vt) * (1.0 - vt) * (1.0 - vt) * top_fade;
            let aa = aura_strength * h_env * vy;

            let mut px = [ar * aa, ag * aa, ab * aa, aa];

            if in_pill_y && x >= bx0 && x < bx1 {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;

                // Soft feathered drop shadow below pill.
                let sd_sh = sd_round_box(
                    fx - cx,
                    fy - (pill_cy + 3.0 * scale),
                    pill_hw,
                    pill_hh,
                    pill_r,
                );
                if sd_sh > -1.0 {
                    let s = (sd_sh.max(0.0) / (9.0 * scale)).clamp(0.0, 4.0);
                    let sh_a = (-s * s).exp() * 0.28 * oa;
                    blend_over(&mut px, 0.04, 0.04, 0.06, sh_a);
                }

                // Dark pill fill + translucent rim highlight.
                let sd_p = sd_round_box(fx - cx, fy - pill_cy, pill_hw, pill_hh, pill_r);
                let cov = (0.5 - sd_p).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_over(&mut px, 0.075, 0.075, 0.09, 0.96 * cov * oa);
                    // Subtle 1px rim (slightly brighter on upper arc).
                    let rim_band = (1.0 - (sd_p + 0.45 * scale).abs() / (0.85 * scale)).clamp(0.0, 1.0);
                    if rim_band > 0.0 {
                        let top_bias = if fy < pill_cy { 0.17 } else { 0.08 };
                        blend_over(&mut px, 1.0, 1.0, 1.0, rim_band * top_bias * cov * oa);
                    }

                    // Live waveform bars inside the pill.
                    let idx_f = (fx - bar_span_start) / bar_step;
                    let idx = idx_f.round() as isize;
                    if idx >= 0 && (idx as usize) < BAR_COUNT {
                        let b_cx = bar_span_start + idx as f32 * bar_step;
                        let b_hh = (2.4 + bars[idx as usize] * bar_bloom * 9.8) * scale * pill_scale;
                        let sd_b = sd_round_box(fx - b_cx, fy - pill_cy, bar_hw, b_hh, bar_r);
                        let b_cov = (0.5 - sd_b).clamp(0.0, 1.0);
                        if b_cov > 0.0 {
                            let (br, bg, bb) = if mode == VisualMode::Transcribing {
                                (0.86, 0.93, 1.0)
                            } else {
                                (0.98, 0.97, 0.96)
                            };
                            blend_over(&mut px, br, bg, bb, 0.96 * b_cov * oa);
                        }
                    }

                    // Live partial transcript preview to the right of the bars.
                    if let Some((strip, stride, tw, th)) = text_strip {
                        if text_alpha > 0.01 && fx < cx + pill_hw - 14.0 * scale {
                            let tx = x as isize - text_x0;
                            let ty = y as isize - text_y0;
                            if tx >= 0 && (tx as usize) < tw && ty >= 0 && (ty as usize) < th {
                                let lum = ((strip[ty as usize * stride + tx as usize] >> 8) & 0xFF) as f32
                                    / 255.0;
                                if lum > 0.01 {
                                    blend_over(&mut px, 0.95, 0.95, 0.97, lum * oa * cov * text_alpha);
                                }
                            }
                        }
                    }
                }
            }

            let a_f = px[3].clamp(0.0, 1.0);
            let a_u8 = (a_f * 255.0 + 0.5) as u8;
            let r_u8 = (px[0].clamp(0.0, a_f) * 255.0 + 0.5) as u8;
            let g_u8 = (px[1].clamp(0.0, a_f) * 255.0 + 0.5) as u8;
            let b_u8 = (px[2].clamp(0.0, a_f) * 255.0 + 0.5) as u8;
            buf[row_off + x] =
                ((a_u8 as u32) << 24) | ((r_u8 as u32) << 16) | ((g_u8 as u32) << 8) | (b_u8 as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_wav_header_and_payload_are_valid() {
        let wav = build_chime_wav(520.0, 740.0, 70, 0.22);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(wav.len(), 44 + data_len);
        assert!(data_len > 2000);
    }

    #[test]
    fn rendered_pixels_respect_premultiplied_alpha_and_clear_edges() {
        let w = 480usize;
        let h = 112usize;
        let mut buf = vec![0u32; w * h];
        let bars = [0.2, 0.4, 0.7, 0.9, 1.0, 0.9, 0.7, 0.5, 0.3, 0.2];
        render_frame(
            &mut buf,
            w,
            h,
            1.0,
            1.0,
            1.0,
            VisualMode::Recording,
            0.8,
            &bars,
        );

        // Pre-multiplied invariant: every channel byte <= alpha byte.
        for &px in &buf {
            let a = (px >> 24) & 0xFF;
            let r = (px >> 16) & 0xFF;
            let g = (px >> 8) & 0xFF;
            let b = px & 0xFF;
            assert!(r <= a && g <= a && b <= a);
        }

        // Top and left/right borders must be completely transparent so no rectangular outline shows.
        assert_eq!(buf[0] >> 24, 0);
        assert_eq!(buf[w / 2] >> 24, 0);
        assert_eq!(buf[(h - 1) * w] >> 24, 0);
        assert_eq!(buf[h * w - 1] >> 24, 0);

        // Center pill + white waveform bars should be present near the bottom-center.
        let center_y = h - 44;
        let center_a = (buf[center_y * w + w / 2] >> 24) & 0xFF;
        assert!(center_a > 220);
    }

    #[test]
    fn tail_preview_keeps_recent_words() {
        assert_eq!(tail_preview("short text", 20), "short text");
        let p = tail_preview("hello world this is a long live dictation test", 24);
        assert!(p.starts_with("..."));
        assert!(p.ends_with("dictation test"));
    }
}
