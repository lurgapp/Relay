use std::sync::Arc;
use std::time::Duration;

use slint::Weak;

use crate::format::{clean_fingerprint, initials};
use crate::MainWindow;

use super::{handlers, AppCommand, AppState};

pub async fn process_command(state: &mut AppState, weak: Weak<MainWindow>, cmd: AppCommand) {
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
        AppCommand::CheckUpdates => handle_check_updates(state, weak),
        AppCommand::OpenUpdateUrl => {
            let url = state.update_url.lock().map(|g| g.clone()).unwrap_or_default();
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

fn handle_check_updates(state: &AppState, weak: Weak<MainWindow>) {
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
