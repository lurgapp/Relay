mod handlers;
mod mapper;
mod thumbs;
mod viewer;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use relay_core::{ChatKind, EngineEvents, RelayEngine};
use slint::{ModelRc, VecModel, Weak};
use tokio::sync::mpsc;

use crate::config::DesktopConfig;
use crate::format::{
    clean_fingerprint, color_index, format_bytes, format_chat_time, initials, node_label,
    radius_label, short_fingerprint,
};
use crate::service::notifications::notify_message;
use crate::transport::ble::BleTransport;
use crate::transport::LanTransport;
use crate::{ChatItem, MainWindow};

pub enum AppCommand {
    OnboardingStart(String),
    SelectChat(String),
    CloseChat,
    SearchChanged(String),
    FilterChanged(i32),
    SendMessage(String),
    AttachFile,
    SetReply { id: String, sender: String, preview: String },
    CancelReply,
    CopyText(String),
    OpenMedia(String),
    ViewerClose,
    ViewerPrev,
    ViewerNext,
    ViewerTogglePlay,
    ViewerSeek(f32),
    ViewerSeekDelta(f64),
    ViewerToggleMute,
    ViewerSave,
    ViewerOpenExternal,
    RevokeMessage(String),
    OpenMyQr,
    OpenGroupQr,
    OpenDiagnostics,
    ConnectPeer(String),
    CreateGroup(String),
    SubmitQr(String),
    SetAutoDelete(i32),
    DeleteSelectedChat,
    LeaveSelectedGroup,
    WipeAll,
    SaveNickname(String),
    CopyFingerprint,
    CopyQrPayload,
    RotateKeys,
    ToggleRelay(bool),
    ToggleBroadcast(bool),
    ToggleAck(bool),
    ToggleTray(bool),
    SetTheme(i32),
    CheckUpdates,
    OpenUpdateUrl,
    ClearRelayPool,
}

pub struct AppState {
    pub engine: Arc<RelayEngine>,
    pub transport: LanTransport,
    pub ble: BleTransport,
    pub config: DesktopConfig,
    pub keyring_backend: String,
    pub selected_chat_id: Option<String>,
    pub search_query: String,
    pub active_filter: i32,
    pub reply_to_id: Option<String>,
    pub cached_fingerprint: String,
    pub cached_qr_payload: String,
    pub pending_texts: Vec<(String, String, Option<String>)>,
    pub tray_unread: Arc<AtomicUsize>,
    pub tray_peers: Arc<AtomicUsize>,
    pub update_url: Arc<std::sync::Mutex<String>>,
    pub viewer: viewer::MediaViewerState,
    pub thumbs: thumbs::ThumbnailCache,
    pub refresh_tx: mpsc::UnboundedSender<()>,
}

impl AppState {
    pub fn show_toast(&self, weak: Weak<MainWindow>, message: &str) {
        let msg = message.to_string();
        let weak_clear = weak.clone();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_toast_text(msg.into());
        });
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let _ = weak_clear.upgrade_in_event_loop(|ui| {
                ui.set_toast_text("".into());
            });
        });
    }

    pub async fn refresh_all(&mut self, weak: Weak<MainWindow>) {
        let engine = Arc::clone(&self.engine);
        let selected_id = self.selected_chat_id.clone();

        let loaded = tokio::task::spawn_blocking(move || {
            let identity = engine.get_identity().ok().flatten();
            let fp = engine.fingerprint().unwrap_or_default();
            let chats = engine.list_chats().unwrap_or_default();
            let contacts = engine.list_contacts().unwrap_or_default();
            let stats = engine.get_stats().ok();
            let messages = match selected_id {
                Some(ref cid) => engine.get_messages(cid.clone(), 200, None).unwrap_or_default(),
                None => Vec::new(),
            };
            (identity, fp, chats, contacts, stats, messages)
        })
        .await;

        let Ok((identity, fp, chats, contacts, stats, messages)) = loaded else {
            return;
        };
        if !fp.is_empty() {
            self.cached_fingerprint = fp.clone();
        }

        let lan_peers = self.transport.snapshot_peers().await;
        let ble_peers = self.ble.snapshot_peers().await;
        let lan_active_count = lan_peers.iter().filter(|p| p.active).count() as i32;
        let ble_peer_count = ble_peers.len() as i32;
        let ble_active = self.ble.is_running();
        let active_peer_count = lan_active_count + ble_peer_count;
        let lan_listening = self.transport.is_listening();
        let total_unread: usize = chats.iter().map(|c| c.unread_count as usize).sum();
        self.tray_unread.store(total_unread, Ordering::Relaxed);
        self.tray_peers
            .store(active_peer_count as usize, Ordering::Relaxed);

        let contacts_map: HashMap<String, _> =
            contacts.into_iter().map(|c| (c.user_id.clone(), c)).collect();

        let broadcast = chats.iter().find(|c| c.kind == ChatKind::Broadcast);
        let nearby_preview = broadcast
            .and_then(|c| {
                let s = mapper::flatten_preview(&c.last_message_preview);
                if s.is_empty() { None } else { Some(s) }
            })
            .unwrap_or_else(|| "Пока тихо. Отправьте первую передачу в эфир.".to_string());
        let nearby_time = broadcast
            .map(|c| format_chat_time(c.last_message_at_ms))
            .unwrap_or_default();
        let nearby_unread = broadcast.map(|c| c.unread_count as i32).unwrap_or(0);

        let q = self.search_query.trim().to_lowercase();
        let filter = self.active_filter;
        let chat_items: Vec<ChatItem> = chats
            .iter()
            .filter(|c| c.kind != ChatKind::Broadcast)
            .filter(|c| match filter {
                1 => c.kind == ChatKind::Direct,
                2 => c.kind == ChatKind::Group,
                _ => true,
            })
            .filter(|c| {
                if q.is_empty() {
                    true
                } else {
                    c.title.to_lowercase().contains(&q)
                        || c.last_message_preview.to_lowercase().contains(&q)
                }
            })
            .map(|c| mapper::map_chat(c, &contacts_map))
            .collect();

        let selected_chat_summary = self
            .selected_chat_id
            .as_deref()
            .and_then(|id| chats.iter().find(|c| c.id == id));
        let selected_chat_item = selected_chat_summary
            .map(|c| mapper::map_chat(c, &contacts_map))
            .unwrap_or_else(|| ChatItem {
                id: self.selected_chat_id.clone().unwrap_or_default().into(),
                title: "Локальный эфир".into(),
                initials: "Э".into(),
                kind: 2,
                ..Default::default()
            });
        let selected_subtitle = mapper::chat_subtitle(
            selected_chat_item.kind,
            active_peer_count,
            selected_chat_item.nearby_count,
        );
        let selected_dot = if selected_chat_item.kind == 1 {
            selected_chat_item.nearby_count > 0
        } else {
            active_peer_count > 0
        };
        let auto_del_sec = selected_chat_summary
            .and_then(|c| c.auto_delete_sec)
            .unwrap_or(0) as i32;

        let by_id: HashMap<String, _> = messages.iter().map(|m| (m.id.clone(), m)).collect();
        let mut thumb_map: HashMap<usize, _> = self
            .thumbs
            .collect_and_schedule(&messages, &self.refresh_tx)
            .into_iter()
            .collect();
        let msg_data: Vec<_> = messages
            .iter()
            .enumerate()
            .map(|(i, m)| mapper::map_message(m, &by_id, thumb_map.remove(&i)))
            .collect();
        let peer_items = mapper::map_peers(&lan_peers, &ble_peers);
        let diag = mapper::map_diagnostics(
            stats.as_ref(),
            ble_active,
            ble_peer_count,
            lan_active_count,
            lan_listening,
            self.config.lan_port,
            &self.keyring_backend,
        );
        let pool_bytes_label = format_bytes(stats.map(|s| s.relay_pool_bytes).unwrap_or(0));
        let fp_short = short_fingerprint(&self.cached_fingerprint);
        let needs_onboarding = identity.is_none();
        let my_nick = identity
            .as_ref()
            .map(|i| i.nickname.clone())
            .unwrap_or_else(|| "Relay".into());
        let my_init = initials(&my_nick);
        let my_idx = color_index(identity.as_ref().map(|i| i.user_id.as_str()).unwrap_or(&my_nick));
        let mesh_active = ble_active || lan_listening || active_peer_count > 0;
        let node_sum = node_label(active_peer_count);
        let rad_label = radius_label(active_peer_count);
        let sel_id = self.selected_chat_id.clone().unwrap_or_default();

        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_needs_onboarding(needs_onboarding);
            ui.set_mesh_active(mesh_active);
            ui.set_node_count(active_peer_count);
            ui.set_node_summary(node_sum.into());
            ui.set_radius_label(rad_label.into());
            ui.set_nearby_preview(nearby_preview.into());
            ui.set_nearby_time(nearby_time.into());
            ui.set_nearby_unread(nearby_unread);
            ui.set_chats(ModelRc::from(Rc::new(VecModel::from(chat_items))));
            ui.set_peers(ModelRc::from(Rc::new(VecModel::from(peer_items))));
            ui.set_selected_chat_id(sel_id.into());
            ui.set_selected_chat(selected_chat_item);
            ui.set_selected_chat_subtitle(selected_subtitle.into());
            ui.set_selected_chat_dot_active(selected_dot);
            ui.set_current_auto_delete_sec(auto_del_sec);
            let msg_items: Vec<_> = msg_data.into_iter().map(|d| d.into_slint()).collect();
            ui.set_messages(ModelRc::from(Rc::new(VecModel::from(msg_items))));
            ui.set_diagnostics(diag);
            ui.set_relay_pool_bytes(pool_bytes_label.into());
            ui.set_fingerprint_short(fp_short.into());
            ui.set_my_nickname(my_nick.into());
            if ui.get_active_modal() != "settings" {
                ui.set_nickname_draft(ui.get_my_nickname());
            }
            ui.set_my_initials(my_init.into());
            ui.set_my_avatar_idx(my_idx);
        });
    }
}

pub async fn run_backend_loop(
    mut state: AppState,
    weak: Weak<MainWindow>,
    mut cmd_rx: mpsc::UnboundedReceiver<AppCommand>,
    mut events_rx: mpsc::UnboundedReceiver<EngineEvents>,
    mut refresh_rx: mpsc::UnboundedReceiver<()>,
) {
    state.refresh_all(weak.clone()).await;
    let mut poll = tokio::time::interval(Duration::from_secs(5));

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                process_command(&mut state, weak.clone(), cmd).await;
            }
            Some(ev) = events_rx.recv() => {
                for w in &ev.warnings {
                    log::info!("RelayCore: {w}");
                }
                let handshake_done = !ev.peers.is_empty();
                for msg in &ev.messages {
                    let is_current = state.selected_chat_id.as_deref() == Some(msg.chat_id.as_str());
                    if !msg.is_outgoing && !is_current {
                        let body = if msg.text.is_empty() { "Вложение" } else { &msg.text };
                        notify_message(&msg.sender_name, body);
                    }
                }
                if handshake_done {
                    handlers::flush_pending_texts(&mut state, weak.clone()).await;
                }
                if !ev.messages.is_empty()
                    || !ev.receipts.is_empty()
                    || !ev.media_progress.is_empty()
                    || !ev.peers.is_empty()
                    || !ev.deleted_chat_ids.is_empty()
                    || !ev.migrated_chats.is_empty()
                    || !ev.revoked_message_ids.is_empty()
                {
                    state.refresh_all(weak.clone()).await;
                }
            }
            Some(()) = refresh_rx.recv() => {
                state.refresh_all(weak.clone()).await;
            }
            _ = poll.tick() => {
                state.refresh_all(weak.clone()).await;
            }
        }
    }
}

async fn process_command(state: &mut AppState, weak: Weak<MainWindow>, cmd: AppCommand) {
    match cmd {
        AppCommand::OnboardingStart(name) => handlers::handle_onboarding(state, weak, name).await,
        AppCommand::SelectChat(id) => {
            state.selected_chat_id = Some(id.clone());
            state.reply_to_id = None;
            let eng = Arc::clone(&state.engine);
            let _ = tokio::task::spawn_blocking(move || eng.mark_chat_read(id)).await;
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_has_reply(false);
                ui.set_reply_sender("".into());
                ui.set_reply_preview("".into());
            });
            state.refresh_all(weak).await;
        }
        AppCommand::CloseChat => {
            state.selected_chat_id = None;
            state.reply_to_id = None;
            state.refresh_all(weak).await;
        }
        AppCommand::SearchChanged(q) => { state.search_query = q; state.refresh_all(weak).await; }
        AppCommand::FilterChanged(f) => { state.active_filter = f; state.refresh_all(weak).await; }
        AppCommand::SendMessage(text) => handlers::handle_send_text(state, weak, text).await,
        AppCommand::AttachFile => handlers::handle_attach_file(state, weak).await,
        AppCommand::SetReply { id, sender, preview } => {
            state.reply_to_id = Some(id);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_has_reply(true);
                ui.set_reply_sender(sender.into());
                ui.set_reply_preview(preview.into());
            });
        }
        AppCommand::CancelReply => {
            state.reply_to_id = None;
            let _ = weak.upgrade_in_event_loop(|ui| ui.set_has_reply(false));
        }
        AppCommand::CopyText(t) => handlers::handle_copy_text(&t, state, weak, "Скопировано"),
        AppCommand::OpenMedia(p) => {
            log::info!("OpenMedia clicked: {p}");
            let eng = Arc::clone(&state.engine);
            let cid = state.selected_chat_id.clone();
            state.viewer.open_path(eng, cid, p, weak).await;
        }
        AppCommand::ViewerClose => state.viewer.close(weak),
        AppCommand::ViewerPrev => state.viewer.prev(weak).await,
        AppCommand::ViewerNext => state.viewer.next(weak).await,
        AppCommand::ViewerTogglePlay => state.viewer.toggle_play(weak),
        AppCommand::ViewerSeek(f) => state.viewer.seek_fraction(f, weak),
        AppCommand::ViewerSeekDelta(d) => state.viewer.seek_delta(d, weak),
        AppCommand::ViewerToggleMute => state.viewer.toggle_mute(weak),
        AppCommand::ViewerSave => state.viewer.save_current(state, weak).await,
        AppCommand::ViewerOpenExternal => state.viewer.play_external(),
        AppCommand::RevokeMessage(msg_id) => {
            if let Some(cid) = state.selected_chat_id.clone() {
                handlers::handle_simple_engine_op(
                    Arc::clone(&state.engine),
                    move |e| e.revoke_message_for_everyone(cid, msg_id),
                    state, weak, Some("Сообщение удалено у всех"),
                ).await;
            }
        }
        AppCommand::OpenMyQr => handlers::handle_open_my_qr(state, weak).await,
        AppCommand::OpenGroupQr => handlers::handle_open_group_qr(state, weak).await,
        AppCommand::OpenDiagnostics => state.refresh_all(weak).await,
        AppCommand::ConnectPeer(raw) => {
            let trimmed = raw.trim().to_string();
            match trimmed.parse::<std::net::SocketAddr>() {
                Ok(addr) => {
                    state.transport.connect_address(addr);
                    state.show_toast(weak, &format!("Подключение к {addr}…"));
                }
                Err(_) => {
                    state.show_toast(weak, "Укажите адрес в формате IP:ПОРТ (напр. 127.0.0.1:47471)");
                }
            }
        }
        AppCommand::CreateGroup(name) => handlers::handle_create_group(state, weak, name).await,
        AppCommand::SubmitQr(raw) => handlers::handle_submit_qr(state, weak, raw).await,
        AppCommand::SetAutoDelete(sec) => {
            if let Some(cid) = state.selected_chat_id.clone() {
                let dur = if sec <= 0 { None } else { Some(sec as u32) };
                handlers::handle_simple_engine_op(
                    Arc::clone(&state.engine),
                    move |e| e.set_chat_auto_delete(cid, dur),
                    state, weak, Some("Таймер автоудаления обновлён"),
                ).await;
            }
        }
        AppCommand::DeleteSelectedChat => {
            if let Some(cid) = state.selected_chat_id.take() {
                handlers::handle_simple_engine_op(
                    Arc::clone(&state.engine),
                    move |e| e.delete_chat(cid, false),
                    state, weak, Some("Чат удалён"),
                ).await;
            }
        }
        AppCommand::LeaveSelectedGroup => {
            if let Some(cid) = state.selected_chat_id.take() {
                handlers::handle_simple_engine_op(
                    Arc::clone(&state.engine),
                    move |e| e.leave_group(cid),
                    state, weak, Some("Вы покинули группу"),
                ).await;
            }
        }
        AppCommand::WipeAll => handlers::handle_wipe(state, weak).await,
        AppCommand::SaveNickname(name) => {
            let trimmed = name.trim().to_string();
            if !trimmed.is_empty() {
                let draft = trimmed.clone();
                let eng = Arc::clone(&state.engine);
                let res = tokio::task::spawn_blocking(move || eng.update_nickname(trimmed)).await;
                match res {
                    Ok(Ok(_)) => {
                        let nick = draft.clone();
                        let init = initials(&nick);
                        let _ = weak.upgrade_in_event_loop(move |ui| {
                            ui.set_my_nickname(nick.into());
                            ui.set_nickname_draft(draft.into());
                            ui.set_my_initials(init.into());
                        });
                        state.refresh_all(weak.clone()).await;
                        state.show_toast(weak, "Имя обновлено");
                    }
                    Ok(Err(err)) => state.show_toast(weak, &format!("Ошибка: {err}")),
                    Err(_) => state.show_toast(weak, "Не удалось обновить имя"),
                }
            }
        }
        AppCommand::CopyFingerprint => {
            let fp = clean_fingerprint(&state.cached_fingerprint);
            handlers::handle_copy_text(&fp, state, weak, "Отпечаток скопирован");
        }
        AppCommand::CopyQrPayload => {
            if let Ok(payload) = state.engine.qr_payload() {
                state.cached_qr_payload = payload.clone();
                handlers::handle_copy_text(&payload, state, weak, "QR-данные скопированы");
            }
        }
        AppCommand::RotateKeys => {
            handlers::handle_simple_engine_op(
                Arc::clone(&state.engine),
                |e| e.rotate_identity(None).map(|_| ()),
                state, weak, Some("Ключи успешно обновлены (Cross-Signing)"),
            ).await;
        }
        AppCommand::ToggleRelay(v) => { state.config.relay_enabled = v; state.config.save(); state.engine.set_relay_enabled(v); }
        AppCommand::ToggleBroadcast(v) => { state.config.broadcast_visible = v; state.config.save(); state.engine.set_broadcast_visible(v); }
        AppCommand::ToggleAck(v) => { state.config.ack_enabled = v; state.config.save(); state.engine.set_ack_enabled(v); }
        AppCommand::ToggleTray(v) => { state.config.close_to_tray = v; state.config.save(); }
        AppCommand::SetTheme(m) => { state.config.theme_mode = m; state.config.save(); }
        AppCommand::CheckUpdates => {
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_update_checking(true);
                ui.set_update_available(false);
                ui.set_update_status("Проверка обновлений…".into());
            });
            let url_slot = Arc::clone(&state.update_url);
            tokio::spawn(async move {
                use crate::service::updates::{check_for_updates, UpdateCheckOutcome};
                let outcome = check_for_updates().await;
                let (status, available, toast) = match outcome {
                    UpdateCheckOutcome::UpToDate => (
                        "У вас установлена последняя версия".to_string(),
                        false,
                        "Установлена актуальная версия Relay".to_string(),
                    ),
                    UpdateCheckOutcome::Available { version, url, summary } => {
                        if let Ok(mut guard) = url_slot.lock() {
                            *guard = url;
                        }
                        let st = if summary.is_empty() {
                            format!("Доступна версия {version}")
                        } else {
                            format!("Доступна {version}: {summary}")
                        };
                        (st, true, format!("Доступно обновление Relay {version}"))
                    }
                    UpdateCheckOutcome::Error(msg) => (msg.clone(), false, msg),
                };
                let weak_clear = weak.clone();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_update_checking(false);
                    ui.set_update_available(available);
                    ui.set_update_status(status.into());
                    ui.set_toast_text(toast.into());
                });
                tokio::time::sleep(Duration::from_secs(3)).await;
                let _ = weak_clear.upgrade_in_event_loop(|ui| {
                    ui.set_toast_text("".into());
                });
            });
        }
        AppCommand::OpenUpdateUrl => {
            let url = state
                .update_url
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            if !url.is_empty() {
                crate::service::updates::open_url(&url);
            }
        }
        AppCommand::ClearRelayPool => {
            handlers::handle_simple_engine_op(
                Arc::clone(&state.engine),
                |e| e.clear_relay_pool(),
                state, weak, Some("Транзитный буфер очищен"),
            ).await;
        }
    }
}
