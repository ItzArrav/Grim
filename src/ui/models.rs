//! Models view: what is on disk (disk / RAM / in use), what can be downloaded, search,
//! delete with a second click to confirm, and background downloads with live progress.
//!
//! Downloads shell out to `curl.exe` (shipped with Windows 10/11) so Grim keeps its tiny
//! dependency footprint; progress is measured from the growing `.part` file.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::state::{fmt_size, lock, same_path, NoticeKind};
use super::icons::{self, Icon};
use super::theme::*;
use super::{DashboardApp, HEAD_H, HEAD_MB, PAD_TOP};

/// Curated multilingual whisper models (English + Hindi need multilingual, never `.en`).
pub struct CatalogModel {
    pub file: &'static str,
    pub display: &'static str,
    pub size_bytes: u64,
    pub ram: &'static str,
    pub blurb: &'static str,
}

const CATALOG: &[CatalogModel] = &[
    CatalogModel {
        file: "ggml-tiny-q5_1.bin",
        display: "tiny-q5_1",
        size_bytes: 32_152_673,
        ram: "~188 MB",
        blurb: "Fastest - weak Hindi",
    },
    CatalogModel {
        file: "ggml-base-q5_1.bin",
        display: "base-q5_1",
        size_bytes: 59_707_625,
        ram: "~260 MB",
        blurb: "Balanced English, passable Hindi",
    },
    CatalogModel {
        file: "ggml-small-q5_1.bin",
        display: "small-q5_1",
        size_bytes: 190_085_487,
        ram: "~499 MB",
        blurb: "Best Hindi & Hinglish - ~4x slower here",
    },
    CatalogModel {
        file: "ggml-medium-q5_0.bin",
        display: "medium-q5_0",
        size_bytes: 539_212_467,
        ram: "~1.1 GB (est.)",
        blurb: "More accurate - slow on CPU",
    },
    CatalogModel {
        file: "ggml-large-v3-turbo-q5_0.bin",
        display: "large-v3-turbo-q5_0",
        size_bytes: 574_041_195,
        ram: "~1.2 GB (est.)",
        blurb: "Large accuracy at turbo speed",
    },
    CatalogModel {
        file: "ggml-large-v3-turbo-q8_0.bin",
        display: "large-v3-turbo-q8_0",
        size_bytes: 874_188_075,
        ram: "~1.5 GB (est.)",
        blurb: "8-bit quantized turbo - sharper English & accents",
    },
    CatalogModel {
        file: "ggml-large-v3-q5_0.bin",
        display: "large-v3-q5_0",
        size_bytes: 1_081_140_203,
        ram: "~2.1 GB (est.)",
        blurb: "Most accurate - very slow on CPU",
    },
];

pub const LANGS: &str = "99 languages";

fn hf_url(file: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{file}")
}

pub struct DownloadState {
    pub file: String,
    pub display: String,
    pub received: u64,
    pub total: u64,
    pub error: Option<String>,
    pub done: bool,
}

pub struct Download {
    pub state: Arc<Mutex<DownloadState>>,
    pub cancel: Arc<AtomicBool>,
}

impl DashboardApp {
    fn models_dir(&self) -> PathBuf {
        match self.shared.config_path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.join("models"),
            _ => PathBuf::from("models"),
        }
    }

    fn downloaded(&self, file: &str) -> bool {
        let path = self.models_dir().join(file);
        path.exists()
    }

    fn download_for(&self, file: &str) -> Option<(u64, u64)> {
        for d in &self.downloads {
            let s = lock(&d.state);
            if s.file == file && s.error.is_none() && !s.done {
                return Some((s.received, s.total));
            }
        }
        None
    }

    fn start_download(&mut self, entry: &'static CatalogModel) {
        if self.download_for(entry.file).is_some() {
            return;
        }
        let dir = self.models_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.flash(format!("Couldn't create {}: {e}", dir.display()), NoticeKind::Error);
            return;
        }
        let dest = dir.join(entry.file);
        let part = dir.join(format!("{}.part", entry.file));
        let _ = std::fs::remove_file(&part);

        let state = Arc::new(Mutex::new(DownloadState {
            file: entry.file.to_string(),
            display: entry.display.to_string(),
            received: 0,
            total: entry.size_bytes,
            error: None,
            done: false,
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        self.downloads.push(Download {
            state: state.clone(),
            cancel: cancel.clone(),
        });

        let ctx = self.ctx.clone();
        let shared = self.shared.clone();
        let url = hf_url(entry.file);
        let display = entry.display.to_string();
        std::thread::Builder::new()
            .name("model-download".into())
            .spawn(move || {
                let mut cmd = std::process::Command::new("curl");
                cmd.args(["--location", "--fail", "--silent", "--show-error", "-o"])
                    .arg(&part)
                    .arg(&url)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                let child = cmd.spawn();

                let mut child = match child {
                    Ok(c) => c,
                    Err(e) => {
                        let mut s = lock(&state);
                        s.error = Some(format!("Couldn't start curl: {e}"));
                        drop(s);
                        ctx.request_repaint();
                        return;
                    }
                };

                let mut cancelled = false;
                let status = loop {
                    if cancel.load(Ordering::Acquire) {
                        let _ = child.kill();
                        cancelled = true;
                        break child.wait().ok();
                    }
                    {
                        let mut s = lock(&state);
                        s.received = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    }
                    ctx.request_repaint();
                    match child.try_wait() {
                        Ok(Some(status)) => break Some(status),
                        Ok(None) => std::thread::sleep(Duration::from_millis(250)),
                        Err(_) => break None,
                    }
                };

                let mut err_text: Option<String> = None;
                if let Some(st) = status {
                    if st.success() && !cancelled {
                        if let Err(e) = std::fs::rename(&part, &dest) {
                            err_text = Some(format!("Couldn't move the file into place: {e}"));
                        }
                    } else if !cancelled {
                        let mut msg = String::new();
                        if let Some(mut err) = child.stderr.take() {
                            use std::io::Read;
                            let _ = err.read_to_string(&mut msg);
                        }
                        let msg = msg.trim();
                        err_text = Some(if msg.is_empty() {
                            format!("Download failed ({st})")
                        } else {
                            msg.to_string()
                        });
                    }
                } else {
                    err_text = Some("Download failed".into());
                }
                if err_text.is_some() || cancelled {
                    let _ = std::fs::remove_file(&part);
                }

                {
                    let mut s = lock(&state);
                    s.error = err_text.clone();
                    s.done = true;
                    if s.error.is_none() && !cancelled {
                        s.received = s.total;
                    }
                }
                if err_text.is_none() && !cancelled {
                    shared.refresh_models();
                    shared.notice(NoticeKind::Success, format!("Downloaded {display}"));
                } else if let Some(e) = err_text {
                    shared.notice(NoticeKind::Error, format!("{display}: {e}"));
                } else {
                    shared.notice(NoticeKind::Info, format!("Cancelled {display} download"));
                }
                ctx.request_repaint();
            })
            .ok();
    }

    // ------------------------------------------------------------------ layout

    fn visible_rows(&self) -> (Vec<usize>, Vec<usize>) {
        let q = self.search_models.trim().to_lowercase();
        let match_q = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
        let models = lock(&self.shared.models).clone();
        let downloaded: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(_, m)| match_q(&m.display))
            .map(|(i, _)| i)
            .collect();
        let available: Vec<usize> = CATALOG
            .iter()
            .enumerate()
            .filter(|(_, c)| !self.downloaded(c.file) && match_q(c.display))
            .map(|(i, _)| i)
            .collect();
        (downloaded, available)
    }

    const ROW_H: f32 = 60.0;
    const SECTION_H: f32 = 36.0;
    const TABLE_HEAD_H: f32 = 34.0;

    pub(super) fn models_height(&self) -> f32 {
        let (d, a) = self.visible_rows();
        let sections = if d.is_empty() { 0.0 } else { Self::SECTION_H + d.len() as f32 * Self::ROW_H };
        let avail = if a.is_empty() { 0.0 } else { Self::SECTION_H + a.len() as f32 * Self::ROW_H };
        let body = sections + avail;
        let body = if body == 0.0 { 120.0 } else { body };
        PAD_TOP + HEAD_H + HEAD_MB + Self::TABLE_HEAD_H + body + 6.0 + 28.0
    }

    pub(super) fn draw_models(&mut self, ui: &mut Ui, area: Rect) {
        // Dev hook: GRIM_UI_DOWNLOAD=ggml-small-q5_1.bin starts a download on the first frame.
        if self.frame <= 1 {
            if let Ok(file) = std::env::var("GRIM_UI_DOWNLOAD") {
                if let Some(entry) = CATALOG.iter().find(|c| c.file == file) {
                    self.start_download(entry);
                }
            }
        }
        let p = ui.painter().clone();
        let compact = self.compact;
        let (left, right, top) = Self::page_head(&p, area, "Models", compact);
        let w = right - left;

        // search (top right, like the screenshot)
        let search_w = if compact { 200.0 } else { 260.0 };
        let search_rect =
            Rect::from_min_size(Pos2::new(right - search_w, top + 2.0), Vec2::new(search_w, 38.0));
        search_box(
            ui,
            search_rect,
            &mut self.search_models,
            "Search models",
            Id::unique("search_models"),
        );
        if !compact {
            Self::page_sub(
                &p,
                left,
                top,
                search_rect.left() - left - 16.0,
                &[(
                    "Multilingual whisper models, downloaded once and run offline.",
                    f_reg(13.0),
                    INK_3,
                )],
            );
        }

        let gy = top + HEAD_H + HEAD_MB;
        let (rows_down, rows_avail) = self.visible_rows();
        let sections = if rows_down.is_empty() { 0.0 } else { Self::SECTION_H + rows_down.len() as f32 * Self::ROW_H };
        let avail = if rows_avail.is_empty() { 0.0 } else { Self::SECTION_H + rows_avail.len() as f32 * Self::ROW_H };
        let body = if sections + avail == 0.0 { 120.0 } else { sections + avail };
        let table = Rect::from_min_size(Pos2::new(left, gy), Vec2::new(w, Self::TABLE_HEAD_H + body + 6.0));
        card(&p, table, R_CARD);

        // column geometry
        let icons_w = 64.0;
        let ram_right = right - 18.0 - icons_w;
        let disk_right = ram_right - 88.0;
        let head_cy = table.top() + 17.0;
        let col_font = f_semi(10.5);
        tracked(&p, Pos2::new(left + 18.0, head_cy), Align2::LEFT_CENTER, "Model", col_font.clone(), INK_4, 0.0);
        tracked(&p, Pos2::new(disk_right, head_cy), Align2::RIGHT_CENTER, "Disk", col_font.clone(), INK_4, 0.0);
        tracked(&p, Pos2::new(ram_right, head_cy), Align2::RIGHT_CENTER, "Memory", col_font, INK_4, 0.0);

        let mut y = table.top() + Self::TABLE_HEAD_H;
        if sections + avail == 0.0 {
            Self::empty_block(
                &p,
                Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, 120.0)),
                "No models match your search.",
                "",
                true,
            );
            return;
        }

        // ---- downloaded ----
        if !rows_down.is_empty() {
            Self::section(&p, left, right, &mut y, "Downloaded");
            let models = lock(&self.shared.models).clone();
            let current = self.draft.model_path(&self.shared.config_path);
            for &idx in &rows_down {
                let m = &models[idx];
                let active = same_path(&m.path, &current) || m.config_path == self.draft.model.path;
                let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, Self::ROW_H));
                self.model_row(ui, &p, row, m, active, disk_right, ram_right, icons_w);
                y += Self::ROW_H;
            }
        }

        // ---- available ----
        if !rows_avail.is_empty() {
            Self::section(&p, left, right, &mut y, "Available");
            for &idx in &rows_avail {
                let entry = &CATALOG[idx];
                let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, Self::ROW_H));
                self.available_row(ui, &p, row, entry, disk_right, ram_right, icons_w);
                y += Self::ROW_H;
            }
        }
    }

    fn section(p: &Painter, left: f32, right: f32, y: &mut f32, label: &str) {
        let r = Rect::from_min_size(Pos2::new(left, *y), Vec2::new(right - left, Self::SECTION_H));
        p.line_segment(
            [Pos2::new(r.left() + 1.0, r.top() + 0.5), Pos2::new(r.right() - 1.0, r.top() + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        tracked(
            p,
            Pos2::new(r.left() + 18.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            f_semi(10.5),
            INK_3,
            0.55,
        );
        *y += Self::SECTION_H;
    }

    fn row_hover(ui: &mut Ui, p: &Painter, row: Rect, key: (&'static str, String)) -> bool {
        let resp = ui.interact(row, ui.make_persistent_id(key), Sense::hover());
        if resp.hovered() {
            p.rect_filled(row, 0, ROW_HOVER);
        }
        resp.hovered()
    }

    fn name_and_meta(p: &Painter, row: Rect, name: &str, meta: &str, badge: Option<(&str, Color32, Color32)>) {
        let name_font = f_med(13.0);
        let max_w = row.width() - 18.0 - 280.0;
        let g = truncated(p, Pos2::new(row.left() + 18.0, row.top() + 12.0), max_w, name, name_font.clone(), INK, -0.08);
        if let Some((label, fg, _bg)) = badge {
            // Status as a small dot plus quiet text, not a glowing pill.
            let bf = f_med(11.0);
            let cy = row.top() + 12.0 + g.size().y * 0.5;
            let bx = row.left() + 18.0 + g.size().x + 10.0;
            p.circle_filled(Pos2::new(bx + 3.0, cy), 3.0, fg);
            text(p, Pos2::new(bx + 9.0, cy), Align2::LEFT_CENTER, label, bf, INK_3);
        }
        text(
            p,
            Pos2::new(row.left() + 18.0, row.top() + 35.0),
            Align2::LEFT_CENTER,
            meta,
            f_reg(11.5),
            INK_3,
        );
    }

    fn meta_for(m: &crate::state::ModelInfo) -> String {
        format!("{LANGS} - {}", m.blurb)
    }

    #[allow(clippy::too_many_arguments)]
    fn model_row(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        row: Rect,
        m: &crate::state::ModelInfo,
        active: bool,
        disk_right: f32,
        ram_right: f32,
        icons_w: f32,
    ) {
        Self::row_hover(ui, p, row, ("model_row", m.display.clone()));
        Self::name_and_meta(
            p,
            row,
            &m.display,
            &Self::meta_for(m),
            active.then_some(("In use", GREEN, GREEN_BG)),
        );
        let num = f_reg(12.0);
        text(p, Pos2::new(disk_right, row.center().y), Align2::RIGHT_CENTER, &m.size_label(), num.clone(), INK_2);
        text(p, Pos2::new(ram_right, row.center().y), Align2::RIGHT_CENTER, &m.ram, num, INK_4);

        // delete (two clicks) + use
        let trash = Rect::from_center_size(
            Pos2::new(row.right() - 18.0 - icons_w + 20.0, row.center().y),
            Vec2::splat(28.0),
        );
        let armed = self
            .delete_armed
            .as_ref()
            .map(|(f, until)| f == &m.display && *until > self.now)
            .unwrap_or(false);
        let tresp = ui.interact(trash, Id::unique(("trash", &m.display)), Sense::click());
        if tresp.hovered() {
            p.rect_filled(trash, 7, FILL);
        }
        icons::draw(
            p,
            Icon::Trash,
            trash.center(),
            15.0,
            if armed { RED } else if tresp.hovered() { INK_2 } else { INK_4 },
            1.6,
        );
        if clickable(tresp, true).clicked() {
            if armed {
                if active {
                    self.flash("Switch to another model before deleting this one", NoticeKind::Info);
                } else if let Err(e) = std::fs::remove_file(&m.path) {
                    self.flash(format!("Couldn't delete: {e}"), NoticeKind::Error);
                } else {
                    self.shared.refresh_models();
                    self.flash(format!("Deleted {}", m.display), NoticeKind::Info);
                }
                self.delete_armed = None;
            } else {
                self.delete_armed = Some((m.display.clone(), self.now + 3.0));
                self.flash(format!("Click the bin again to delete {}", m.display), NoticeKind::Info);
            }
        }

        let chev = Rect::from_center_size(
            Pos2::new(row.right() - 18.0 - 14.0, row.center().y),
            Vec2::splat(28.0),
        );
        let chresp = ui.interact(chev, Id::unique(("use", &m.display)), Sense::click());
        if chresp.hovered() {
            p.rect_filled(chev, 7, FILL);
        }
        icons::draw(
            p,
            Icon::ChevRight,
            chev.center(),
            15.0,
            if chresp.hovered() { INK } else { INK_4 },
            1.7,
        );
        if hint(clickable(chresp, true), "Use this model").clicked() && !active {
            self.draft.model.path = m.config_path.clone();
            self.model_name = m.display.split('-').next().unwrap_or(&m.display).to_string();
            self.save_draft(Some(format!("Switched to {}", m.display)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn available_row(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        row: Rect,
        entry: &'static CatalogModel,
        disk_right: f32,
        ram_right: f32,
        icons_w: f32,
    ) {
        Self::row_hover(ui, p, row, ("avail_row", entry.display.to_string()));
        let progress = self.download_for(entry.file);
        Self::name_and_meta(
            p,
            row,
            entry.display,
            &format!("{LANGS} - {}", entry.blurb),
            None,
        );
        let num = f_reg(12.0);
        let disk_text = match progress {
            Some((rec, total)) => {
                let pct = if total > 0 { (rec as f64 / total as f64 * 100.0) as u32 } else { 0 };
                format!("{pct}%")
            }
            None => fmt_size(entry.size_bytes),
        };
        text(p, Pos2::new(disk_right, row.center().y), Align2::RIGHT_CENTER, &disk_text, num.clone(), INK_2);
        text(p, Pos2::new(ram_right, row.center().y), Align2::RIGHT_CENTER, entry.ram, num, INK_4);

        let btn = Rect::from_center_size(
            Pos2::new(row.right() - 18.0 - icons_w + 34.0, row.center().y),
            Vec2::splat(28.0),
        );

        if let Some((rec, total)) = progress {
            // progress bar under the name + cancel button
            let track = Rect::from_min_size(
                Pos2::new(row.left() + 18.0, row.top() + 45.0),
                Vec2::new((row.width() - 36.0 - 120.0).max(80.0), 4.0),
            );
            p.rect_filled(track, 2, FILL);
            let frac = if total > 0 { (rec as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
            p.rect_filled(
                Rect::from_min_size(track.min, Vec2::new(track.width() * frac, 4.0)),
                2,
                GREEN_DOT,
            );
            let cancel = ui.interact(btn, Id::unique(("cancel_dl", entry.file)), Sense::click());
            if cancel.hovered() {
                p.rect_filled(btn, 7, FILL);
            }
            icons::draw(p, Icon::X, btn.center(), 15.0, if cancel.hovered() { INK } else { INK_4 }, 1.7);
            if hint(clickable(cancel, true), "Cancel download").clicked() {
                for d in &self.downloads {
                    if lock(&d.state).file == entry.file {
                        d.cancel.store(true, Ordering::Release);
                    }
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        } else {
            let resp = ui.interact(btn, Id::unique(("dl", entry.file)), Sense::click());
            if resp.hovered() {
                p.rect_filled(btn, 7, FILL);
            }
            icons::draw(p, Icon::Download, btn.center(), 15.0, if resp.hovered() { INK } else { INK_3 }, 1.7);
            if hint(clickable(resp, true), "Download").clicked() {
                self.start_download(entry);
            }
        }
    }

    /// Drops finished download rows (their result is already in `shared.models` / a toast).
    pub(super) fn prune_downloads(&mut self) {
        self.downloads.retain(|d| {
            let s = lock(&d.state);
            !s.done
        });
        if self.downloads.iter().any(|d| !lock(&d.state).done) {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
        if let Some((_, until)) = &self.delete_armed {
            if *until <= self.now {
                self.delete_armed = None;
            }
        }
    }
}
