use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TrayAction {
    ShowWindow,
    Quit,
}

#[derive(Clone)]
pub struct TrayState {
    pub unread: Arc<AtomicUsize>,
    pub peers: Arc<AtomicUsize>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub actions: UnboundedSender<TrayAction>,
}

/// Handle kept alive on the main UI thread so the Win32 `Shell_NotifyIconW`
/// tray icon stays registered and receives messages from winit's event loop.
pub struct TrayHandle {
    #[cfg(windows)]
    _icon: tray_icon::TrayIcon,
    #[cfg(windows)]
    _timer: slint::Timer,
}

#[cfg(windows)]
pub fn init_tray(state: TrayState) -> Option<TrayHandle> {
    use std::time::Duration;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let menu = Menu::new();
    let open_item = MenuItem::new("Открыть Relay", true, None);
    let status_item = MenuItem::new("Mesh активен • Узлов рядом: 0", false, None);
    let sep = PredefinedMenuItem::separator();
    let quit_item = MenuItem::new("Выход", true, None);

    let _ = menu.append(&open_item);
    let _ = menu.append(&status_item);
    let _ = menu.append(&sep);
    let _ = menu.append(&quit_item);

    let icon = load_tray_icon()?;
    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Relay Mesh")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(t) => t,
        Err(err) => {
            log::warn!("System tray unavailable: {err}");
            return None;
        }
    };

    let open_id = open_item.id().clone();
    let quit_id = quit_item.id().clone();
    let last_label = std::cell::RefCell::new(String::new());
    let status_item_poll = status_item;

    let timer = slint::Timer::default();
    let state_poll = state.clone();
    let tray_tip = tray.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(150),
        move || {
            let menu_rx = MenuEvent::receiver();
            while let Ok(ev) = menu_rx.try_recv() {
                if ev.id == open_id {
                    let _ = state_poll.actions.send(TrayAction::ShowWindow);
                } else if ev.id == quit_id {
                    let _ = state_poll.actions.send(TrayAction::Quit);
                }
            }
            let icon_rx = TrayIconEvent::receiver();
            while let Ok(ev) = icon_rx.try_recv() {
                match ev {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        let _ = state_poll.actions.send(TrayAction::ShowWindow);
                    }
                    _ => {}
                }
            }

            let peers = state_poll.peers.load(Ordering::Relaxed);
            let unread = state_poll.unread.load(Ordering::Relaxed);
            let status_text = if unread > 0 {
                format!("Узлов рядом: {peers} • Непрочитано: {unread}")
            } else {
                format!("Узлов рядом: {peers}")
            };
            let mut prev = last_label.borrow_mut();
            if *prev != status_text {
                let tooltip = if unread > 0 {
                    format!("Relay — Непрочитанных: {unread} • Узлов рядом: {peers}")
                } else {
                    format!("Relay Mesh — Узлов рядом: {peers}")
                };
                status_item_poll.set_text(&status_text);
                let _ = tray_tip.set_tooltip(Some(tooltip));
                *prev = status_text;
            }
        },
    );

    log::info!("Windows system tray (Shell_NotifyIconW) active");
    Some(TrayHandle {
        _icon: tray,
        _timer: timer,
    })
}

#[cfg(not(windows))]
pub fn init_tray(_state: TrayState) -> Option<TrayHandle> {
    let _ = (_state.unread.load(Ordering::Relaxed), _state.peers.load(Ordering::Relaxed));
    None
}

#[cfg(windows)]
fn load_tray_icon() -> Option<tray_icon::Icon> {
    // Decode exact embedded multi-size relay.ico (generated from relay.svg)
    let bytes = include_bytes!("../../assets/relay.ico");
    if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico) {
        let resized = img
            .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        if let Ok(icon) = tray_icon::Icon::from_rgba(resized.into_raw(), 32, 32) {
            return Some(icon);
        }
    }
    // Pure-Rust fallback matching relay.svg concentric rings
    let size: u32 = 32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let center = (size as f32 - 1.0) / 2.0;
    let max_r = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let r = (dx * dx + dy * dy).sqrt();
            let px: [u8; 4] = if r > max_r {
                [0, 0, 0, 0]
            } else if r < 2.2 {
                [255, 255, 255, 255]
            } else if (r - 5.2).abs() < 1.3 {
                [255, 255, 255, 220]
            } else if (r - 9.8).abs() < 1.5 {
                [46, 166, 255, 245]
            } else {
                [11, 11, 14, 255]
            };
            data.extend_from_slice(&px);
        }
    }
    tray_icon::Icon::from_rgba(data, size, size).ok()
}
