//! System tray icon (tray-icon + muda). Lives on its own thread with a Win32 message pump.
//!
//! Menu: Open Grim - Start / stop dictation - Quit. Left-clicking the tray icon also opens the
//! dashboard. The tray is the only always-on "UI": it costs a few hundred KB and 0% CPU.

use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, Sender};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::icon;
use crate::state::{lock, AppCommand, Shared};

/// Thread message used to push a new tooltip/status into the tray thread.
pub const WM_GRIM_UPDATE: u32 = 0x8000 + 1;

/// Tray icon badge colours: idle (no dot), listening (orange), transcribing (blue).
const BADGES: [Option<(u8, u8, u8)>; 3] = [
    None,
    Some((0xC2, 0x41, 0x0C)),
    Some((0x3A, 0x62, 0xA8)),
];

pub fn spawn(shared: Arc<Shared>) -> Result<()> {
    let (ready_tx, ready_rx) = bounded::<Result<()>>(1);

    thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            let app_tx: Sender<AppCommand> = shared.app_tx.clone();
            let menu = Menu::new();
            let open_item = MenuItem::new("Open Grim", true, None);
            let toggle_item = MenuItem::new("Start / stop dictation", true, None);
            let meeting_item = MenuItem::new("Start / stop meeting notes", true, None);
            let sep = PredefinedMenuItem::separator();
            let quit_item = MenuItem::new("Quit Grim", true, None);
            if let Err(e) = menu.append_items(&[&open_item, &toggle_item, &meeting_item, &sep, &quit_item]) {
                let _ = ready_tx.send(Err(anyhow!("building tray menu: {e}")));
                return;
            }

            let open_id = open_item.id().clone();
            let toggle_id = toggle_item.id().clone();
            let meeting_id = meeting_item.id().clone();
            let quit_id = quit_item.id().clone();
            let tx = app_tx.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                let cmd = if event.id == open_id {
                    Some(AppCommand::OpenUi)
                } else if event.id == toggle_id {
                    Some(AppCommand::Toggle)
                } else if event.id == meeting_id {
                    Some(AppCommand::ToggleMeeting)
                } else if event.id == quit_id {
                    Some(AppCommand::Quit)
                } else {
                    None
                };
                if let Some(cmd) = cmd {
                    let _ = tx.send(cmd);
                }
            })));

            let tx_click = app_tx.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = tx_click.send(AppCommand::OpenUi);
                }
            }));

            let status = (shared.tray_status.load(Ordering::Acquire) as usize).min(BADGES.len() - 1);
            let tray_icon = match Icon::from_rgba(icon::brand_rgba_dot(32, BADGES[status]), 32, 32) {
                Ok(i) => i,
                Err(e) => {
                    let _ = ready_tx.send(Err(anyhow!("tray icon pixels: {e}")));
                    return;
                }
            };

            let tray: TrayIcon = match TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_icon(tray_icon)
                .with_tooltip("Grim \u{2014} local dictation")
                .with_menu_on_left_click(false)
                .build()
            {
                Ok(t) => t,
                Err(e) => {
                    let _ = ready_tx.send(Err(anyhow!("creating tray icon: {e}")));
                    return;
                }
            };

            #[cfg(windows)]
            {
                // Let other threads post tooltip updates to this thread's message queue.
                let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
                shared.tray_tid.store(tid, Ordering::Release);
                let _ = ready_tx.send(Ok(()));

                // tray-icon creates a hidden window on this thread; it needs a message pump for
                // clicks, menu commands and its timers.
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{
                        DispatchMessageW, GetMessageW, TranslateMessage, MSG,
                    };
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        if msg.message == WM_GRIM_UPDATE {
                            let tip = lock(&shared.tray_tip).clone();
                            let _ = tray.set_tooltip(Some(tip.as_str()));
                            let status =
                                (shared.tray_status.load(Ordering::Acquire) as usize).min(BADGES.len() - 1);
                            if let Ok(ic) = Icon::from_rgba(icon::brand_rgba_dot(32, BADGES[status]), 32, 32) {
                                let _ = tray.set_icon(Some(ic));
                            }
                            continue;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                shared.tray_tid.store(0, Ordering::Release);
            }
            #[cfg(not(windows))]
            {
                let (wake_tx, wake_rx) = bounded::<()>(8);
                *lock(&shared.tray_wake) = Some(wake_tx);
                let _ = ready_tx.send(Ok(()));

                while wake_rx.recv().is_ok() {
                    while wake_rx.try_recv().is_ok() {}
                    let tip = lock(&shared.tray_tip).clone();
                    let _ = tray.set_tooltip(Some(tip.as_str()));
                    let status =
                        (shared.tray_status.load(Ordering::Acquire) as usize).min(BADGES.len() - 1);
                    if let Ok(ic) = Icon::from_rgba(icon::brand_rgba_dot(32, BADGES[status]), 32, 32) {
                        let _ = tray.set_icon(Some(ic));
                    }
                }
                *lock(&shared.tray_wake) = None;
            }
            drop(tray);
        })?;

    ready_rx
        .recv()
        .map_err(|_| anyhow!("tray thread died before starting"))?
}
