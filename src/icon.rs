//! Programmatically drawn brand mark (dark rounded square + white waveform bars), shared by the
//! tray icon and the dashboard window icon. No image files or image crates needed.

fn sd_round_rect(px: f32, py: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let qx = px.abs() - half_w + r;
    let qy = py.abs() - half_h + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn sd_capsule(dx: f32, dy: f32, half_len: f32, r: f32) -> f32 {
    let qx = dx.abs();
    let qy = dy.abs() - half_len;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// RGBA pixels, `size x size`, straight alpha. `size` 32 for the tray, 64+ for the window icon.
pub fn brand_rgba(size: u32) -> Vec<u8> {
    brand_rgba_dot(size, None)
}

/// Same mark with an optional status badge (a dot with a white ring) in the bottom-right
/// corner: orange while listening, blue while transcribing.
pub fn brand_rgba_dot(size: u32, dot: Option<(u8, u8, u8)>) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    let half = s * 0.5 - s * 0.02;
    let radius = s * 0.28;
    let bar_xs = [-0.30f32, -0.15, 0.0, 0.15, 0.30];
    let bar_half = [0.10f32, 0.23, 0.34, 0.23, 0.10];
    let bar_r = s * 0.05;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5 - s * 0.5;
            let py = y as f32 + 0.5 - s * 0.5;
            let alpha = (0.5 - sd_round_rect(px, py, half, half, radius)).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let mut cov = 0.0f32;
            for i in 0..5 {
                let d = sd_capsule(px - bar_xs[i] * s, py, bar_half[i] * s - bar_r, bar_r);
                cov = cov.max((0.5 - d).clamp(0.0, 1.0));
            }
            let r = 0x16 as f32 + (255.0 - 0x16 as f32) * cov;
            let g = 0x15 as f32 + (255.0 - 0x15 as f32) * cov;
            let b = 0x0F as f32 + (255.0 - 0x0F as f32) * cov;
            let idx = ((y * size + x) * 4) as usize;
            out[idx] = r.round() as u8;
            out[idx + 1] = g.round() as u8;
            out[idx + 2] = b.round() as u8;
            out[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    if let Some((dr, dg, db)) = dot {
        let center = s * 0.74;
        let radius = s * 0.16;
        let ring = s * 0.055;
        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 + 0.5 - center;
                let dy = y as f32 + 0.5 - center;
                let d = (dx * dx + dy * dy).sqrt();
                let idx = ((y * size + x) * 4) as usize;
                let mut px = [out[idx], out[idx + 1], out[idx + 2], out[idx + 3]];
                let ring_cov = (radius + ring - d).clamp(0.0, 1.0);
                if ring_cov > 0.0 {
                    blend(&mut px, (255, 255, 255, (ring_cov * 255.0) as u8));
                }
                let dot_cov = (radius - d).clamp(0.0, 1.0);
                if dot_cov > 0.0 {
                    blend(&mut px, (dr, dg, db, (dot_cov * 255.0) as u8));
                }
                out[idx..idx + 4].copy_from_slice(&px);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_badge_changes_the_icon() {
        let idle = brand_rgba(32);
        let rec = brand_rgba_dot(32, Some((0xC2, 0x41, 0x0C)));
        assert_ne!(idle, rec);
        assert_eq!(idle.len(), 32 * 32 * 4);
        // the badge sits in the bottom-right quadrant and is opaque orange
        let idx = ((26 * 32) + 26) * 4;
        assert!(rec[idx + 3] > 0);
        assert!(rec[idx] > idle[idx]);
    }
}

/// Writes a multi-size Windows `.ico` (16-256 px) of the brand mark.
/// Used by `grim --export-icon assets/grim.ico`; the file is embedded into the exe by build.rs.
pub fn write_ico(path: &std::path::Path) -> std::io::Result<()> {
    const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for size in SIZES {
        let rgba = brand_rgba(size);
        let h = size as usize;
        let mask_row = ((h + 31) / 32) * 4;
        let xor_len = h * h * 4;
        let dib_len = 40 + xor_len + mask_row * h;
        let mut dib = Vec::with_capacity(dib_len);
        // BITMAPINFOHEADER (height doubled: XOR image + AND mask)
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(h as i32).to_le_bytes());
        dib.extend_from_slice(&((h * 2) as i32).to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib.extend_from_slice(&(xor_len as u32).to_le_bytes());
        dib.extend_from_slice(&[0u8; 16]); // dpi + palette counts
        // XOR pixels: BGRA, bottom-up
        for y in (0..h).rev() {
            for x in 0..h {
                let i = (y * h + x) * 4;
                dib.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        // AND mask: 1 = transparent
        for y in (0..h).rev() {
            let mut row = vec![0u8; mask_row];
            for x in 0..h {
                if rgba[(y * h + x) * 4 + 3] == 0 {
                    row[x / 8] |= 0x80 >> (x % 8);
                }
            }
            dib.extend_from_slice(&row);
        }
        images.push((size, dib));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + images.len() * 16;
    for (size, dib) in &images {
        let s = if *size >= 256 { 0 } else { *size as u8 };
        out.push(s); // width
        out.push(s); // height
        out.push(0); // palette
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += dib.len();
    }
    for (_, dib) in &images {
        out.extend_from_slice(dib);
    }
    std::fs::write(path, out)
}

/// Straight-alpha source-over in place.
fn blend(dst: &mut [u8; 4], src: (u8, u8, u8, u8)) {
    let sa = src.3 as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return;
    }
    for i in 0..3 {
        let sc = [src.0, src.1, src.2][i] as f32;
        let dc = dst[i] as f32;
        dst[i] = ((sc * sa + dc * da * (1.0 - sa)) / oa).round() as u8;
    }
    dst[3] = (oa * 255.0).round() as u8;
}
