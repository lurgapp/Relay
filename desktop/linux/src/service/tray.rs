use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ksni::menu::{StandardItem, SubMenu};
use ksni::{Icon, MenuItem, ToolTip, Tray, TrayMethods};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone, Copy)]
pub enum TrayAction {
    ShowWindow,
    Quit,
}

#[derive(Clone)]
pub struct TrayState {
    pub unread: Arc<AtomicUsize>,
    pub peers: Arc<AtomicUsize>,
    pub actions: UnboundedSender<TrayAction>,
}

struct RelayTray {
    state: TrayState,
}

impl Tray for RelayTray {
    fn id(&self) -> String {
        "dev.relay.desktop".to_string()
    }

    fn title(&self) -> String {
        "Relay".to_string()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![render_tray_icon(32)]
    }

    fn tool_tip(&self) -> ToolTip {
        let unread = self.state.unread.load(Ordering::Relaxed);
        let peers = self.state.peers.load(Ordering::Relaxed);
        let description = if unread > 0 {
            format!("Непрочитанных: {unread} • Узлов рядом: {peers}")
        } else {
            format!("Mesh активен • Узлов рядом: {peers}")
        };
        ToolTip {
            title: "Relay Mesh".to_string(),
            description,
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.state.actions.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let peers = self.state.peers.load(Ordering::Relaxed);
        let unread = self.state.unread.load(Ordering::Relaxed);
        let status_label = if unread > 0 {
            format!("Узлов рядом: {peers} • Непрочитано: {unread}")
        } else {
            format!("Узлов рядом: {peers}")
        };
        vec![
            MenuItem::Standard(StandardItem {
                label: "Открыть Relay".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.state.actions.send(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }),
            MenuItem::SubMenu(SubMenu {
                label: status_label,
                enabled: false,
                submenu: vec![],
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Выход".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.state.actions.send(TrayAction::Quit);
                }),
                ..Default::default()
            }),
        ]
    }
}

pub fn spawn_tray(state: TrayState) {
    tokio::spawn(async move {
        let tray = RelayTray { state };
        match tray.disable_dbus_name(false).spawn().await {
            Ok(_handle) => {
                log::info!("System tray (StatusNotifierItem) active");
                std::future::pending::<()>().await;
            }
            Err(err) => {
                log::warn!("System tray unavailable: {err}");
            }
        }
    });
}

/// Renders Relay's concentric radio logo directly into ARGB32 network-byte-order
/// pixels expected by the StatusNotifierItem protocol.
fn render_tray_icon(size: i32) -> Icon {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let center = (size as f32 - 1.0) / 2.0;
    let max_r = size as f32 / 2.0;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let r = (dx * dx + dy * dy).sqrt();
            let (a, red, green, blue) = if r > max_r {
                (0, 0, 0, 0)
            } else if r < 2.2 {
                (255, 255, 255, 255)
            } else if (r - 5.2).abs() < 1.3 {
                (220, 255, 255, 255)
            } else if (r - 9.8).abs() < 1.5 {
                (245, 46, 166, 255)
            } else {
                (255, 11, 11, 14)
            };
            data.extend_from_slice(&[a, red, green, blue]);
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}
