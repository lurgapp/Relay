use std::sync::Arc;

use relay_core::{RelayEngine, RelayError};
use slint::Weak;

use crate::config::DesktopConfig;
use crate::keyring;
use crate::qr::generate_qr_image;
use crate::service::files::{
    detect_media_type, open_media_file, pick_file_dialog, validate_file_for_send,
    DESKTOP_CHUNK_SIZE,
};
use crate::MainWindow;

use super::AppState;

pub async fn handle_onboarding(state: &mut AppState, weak: Weak<MainWindow>, name: String) {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let _ = weak.upgrade_in_event_loop(|ui| {
        ui.set_onboarding_busy(true);
        ui.set_onboarding_error("".into());
    });
    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || engine.init_identity(trimmed)).await;
    match res {
        Ok(Ok(_)) => {
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_onboarding_busy(false);
                ui.set_needs_onboarding(false);
            });
            state.refresh_all(weak.clone()).await;
            state.show_toast(weak, "Ключи созданы. Mesh-узел готов к работе.");
        }
        Ok(Err(err)) => {
            let msg = err.to_string();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_onboarding_busy(false);
                ui.set_onboarding_error(msg.into());
            });
        }
        Err(_) => {
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_onboarding_busy(false);
                ui.set_onboarding_error("Внутренняя ошибка инициализации".into());
            });
        }
    }
}

pub async fn handle_send_text(state: &mut AppState, weak: Weak<MainWindow>, text: String) {
    let Some(chat_id) = state.selected_chat_id.clone() else {
        return;
    };
    let trimmed = text.replace("\r\n", "\n").replace('\r', "\n").trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let reply_to = state.reply_to_id.take();
    let engine = Arc::clone(&state.engine);
    let cid = chat_id.clone();
    let text_retry = trimmed.clone();
    let reply_retry = reply_to.clone();
    let res = tokio::task::spawn_blocking(move || {
        engine.send_text_message(cid, trimmed, reply_to)
    })
    .await;

    match res {
        Ok(Ok(_)) => {
            state.transport.wake_outbound();
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_composer_text("".into());
                ui.set_has_reply(false);
                ui.set_reply_sender("".into());
                ui.set_reply_preview("".into());
            });
            state.refresh_all(weak).await;
        }
        Ok(Err(RelayError::SessionMissing { peer_id })) => {
            log::info!("Noise_XX session missing for {peer_id}; handshake queued, buffering message");
            state.pending_texts.push((chat_id, text_retry, reply_retry));
            state.transport.wake_outbound();
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_composer_text("".into());
                ui.set_has_reply(false);
                ui.set_reply_sender("".into());
                ui.set_reply_preview("".into());
            });
            state.show_toast(weak, "Устанавливаем E2EE-сессию (Noise XX)…");
        }
        Ok(Err(err)) => {
            log::warn!("send_text_message error: {err}");
            state.show_toast(weak, &format!("Ошибка отправки: {err}"));
        }
        Err(_) => state.show_toast(weak, "Не удалось отправить сообщение"),
    }
}

pub async fn flush_pending_texts(state: &mut AppState, weak: Weak<MainWindow>) {
    if state.pending_texts.is_empty() {
        return;
    }
    let pending = std::mem::take(&mut state.pending_texts);
    let mut still_pending = Vec::new();
    let mut sent_any = false;
    for (chat_id, text, reply_to) in pending {
        let engine = Arc::clone(&state.engine);
        let cid = chat_id.clone();
        let t = text.clone();
        let r = reply_to.clone();
        match tokio::task::spawn_blocking(move || engine.send_text_message(cid, t, r)).await {
            Ok(Ok(_)) => {
                sent_any = true;
                log::info!("Sent buffered E2EE message to chat {chat_id}");
            }
            Ok(Err(RelayError::SessionMissing { .. })) => {
                still_pending.push((chat_id, text, reply_to));
            }
            Ok(Err(err)) => {
                log::warn!("Failed to flush buffered E2EE message: {err}");
                state.show_toast(weak.clone(), &format!("Ошибка отправки: {err}"));
            }
            Err(_) => {}
        }
    }
    state.pending_texts = still_pending;
    if sent_any {
        state.transport.wake_outbound();
        state.show_toast(weak.clone(), "E2EE-сессия установлена, сообщение отправлено");
        state.refresh_all(weak).await;
    }
}

pub async fn handle_attach_file(state: &mut AppState, weak: Weak<MainWindow>) {
    let Some(chat_id) = state.selected_chat_id.clone() else {
        return;
    };
    if chat_id == "nearby" {
        state.show_toast(weak, "Файлы нельзя отправлять в общий эфир «Рядом»");
        return;
    }
    let Some(path) = pick_file_dialog().await else {
        return;
    };
    send_file_path(state, weak, chat_id, path).await;
}

pub async fn send_file_path(
    state: &mut AppState,
    weak: Weak<MainWindow>,
    chat_id: String,
    path: std::path::PathBuf,
) {
    if let Err(msg) = validate_file_for_send(&path) {
        state.show_toast(weak, &msg);
        return;
    }
    let media_type = detect_media_type(&path);
    let path_str = path.to_string_lossy().to_string();
    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || {
        engine.send_media_message_chunked(chat_id, path_str, media_type, DESKTOP_CHUNK_SIZE)
    })
    .await;
    match res {
        Ok(Ok(_)) => {
            state.transport.wake_outbound();
            state.show_toast(weak.clone(), "Файл поставлен в очередь отправки");
            state.refresh_all(weak).await;
        }
        Ok(Err(RelayError::SessionMissing { peer_id })) => {
            log::info!("Media send waiting for Noise_XX session with {peer_id}");
            state.transport.wake_outbound();
            state.show_toast(
                weak,
                "Устанавливаем E2EE-сессию (Noise XX)… Повторите отправку через пару секунд",
            );
        }
        Ok(Err(err)) => {
            log::warn!("send_media_message_chunked error: {err}");
            state.show_toast(weak, &format!("Ошибка файла: {err}"));
        }
        Err(_) => state.show_toast(weak, "Сбой при чтении файла"),
    }
}

pub async fn handle_create_group(state: &mut AppState, weak: Weak<MainWindow>, name: String) {
    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || engine.create_group(name)).await;
    match res {
        Ok(Ok(group)) => {
            state.selected_chat_id = Some(group.group_id);
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_active_modal("".into());
                ui.set_modal_error("".into());
            });
            state.refresh_all(weak.clone()).await;
            state.show_toast(weak, "Группа создана");
        }
        Ok(Err(err)) => {
            let msg = err.to_string();
            let _ = weak.upgrade_in_event_loop(move |ui| ui.set_modal_error(msg.into()));
        }
        Err(_) => {}
    }
}

pub async fn handle_submit_qr(state: &mut AppState, weak: Weak<MainWindow>, raw: String) {
    let payload = raw.trim().to_string();
    if payload.is_empty() {
        return;
    }
    let engine = Arc::clone(&state.engine);
    let is_group = payload.contains("group");
    let res = tokio::task::spawn_blocking(move || {
        if is_group {
            engine.join_group_from_qr(payload).map(|g| g.group_id)
        } else {
            engine
                .add_contact_from_qr(payload)
                .map(|c| c.direct_chat_id)
        }
    })
    .await;

    match res {
        Ok(Ok(chat_id)) => {
            state.selected_chat_id = Some(chat_id);
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.set_active_modal("".into());
                ui.set_modal_error("".into());
            });
            state.refresh_all(weak.clone()).await;
            state.show_toast(weak, if is_group { "Вы присоединились к группе" } else { "Контакт добавлен" });
        }
        Ok(Err(err)) => {
            let msg = err.to_string();
            let _ = weak.upgrade_in_event_loop(move |ui| ui.set_modal_error(msg.into()));
        }
        Err(_) => {}
    }
}

pub async fn handle_open_my_qr(state: &AppState, weak: Weak<MainWindow>) {
    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || {
        let payload = engine.qr_payload()?;
        let nick = engine.get_identity()?.map(|i| i.nickname).unwrap_or_else(|| "Relay".into());
        Ok::<_, relay_core::RelayError>((nick, payload))
    })
    .await;
    if let Ok(Ok((nick, payload))) = res {
        let payload_ui = payload.clone();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Ok(img) = generate_qr_image(&payload_ui, 6) {
                ui.set_qr_image(img);
            }
            ui.set_qr_title(nick.into());
            ui.set_qr_subtitle("Покажите этот код собеседнику для обмена ключами".into());
            ui.set_qr_payload(payload_ui.into());
            ui.set_active_modal("my-qr".into());
        });
    }
}

pub async fn handle_open_group_qr(state: &AppState, weak: Weak<MainWindow>) {
    let Some(chat_id) = state.selected_chat_id.clone() else {
        return;
    };
    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || engine.export_group_qr(chat_id)).await;
    if let Ok(Ok(payload)) = res {
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Ok(img) = generate_qr_image(&payload, 6) {
                ui.set_qr_image(img);
            }
            ui.set_qr_title("QR-код группы".into());
            ui.set_qr_subtitle("Передайте этот код участникам для входа в группу".into());
            ui.set_qr_payload(payload.into());
            ui.set_active_modal("group-qr".into());
        });
    } else {
        state.show_toast(weak, "Не удалось получить QR группы");
    }
}

pub async fn handle_wipe(state: &mut AppState, weak: Weak<MainWindow>) {
    let engine = Arc::clone(&state.engine);
    let _ = tokio::task::spawn_blocking(move || engine.panic_wipe()).await;
    let data_dir = DesktopConfig::data_dir();
    if let Ok(rotated) = keyring::rotate_master_key(&data_dir).await {
        let eng = Arc::clone(&state.engine);
        let key = rotated.key.to_vec();
        let _ = tokio::task::spawn_blocking(move || eng.rekey_database(key)).await;
        state.keyring_backend = rotated.backend_label;
    }
    state.selected_chat_id = None;
    state.reply_to_id = None;
    let _ = weak.upgrade_in_event_loop(|ui| {
        ui.set_active_modal("".into());
        ui.set_selected_chat_id("".into());
        ui.set_needs_onboarding(true);
    });
    state.refresh_all(weak).await;
}

pub fn handle_copy_text(text: &str, state: &AppState, weak: Weak<MainWindow>, toast: &str) {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(text.to_string());
        state.show_toast(weak, toast);
    }
}

pub fn handle_open_media(path: &str) {
    open_media_file(path);
}

pub async fn handle_simple_engine_op<F>(
    engine: Arc<RelayEngine>,
    op: F,
    state: &mut AppState,
    weak: Weak<MainWindow>,
    ok_toast: Option<&str>,
) where
    F: FnOnce(&RelayEngine) -> Result<(), RelayError> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || op(&engine)).await {
        Ok(Ok(())) => {
            if let Some(msg) = ok_toast {
                state.show_toast(weak.clone(), msg);
            }
            state.refresh_all(weak).await;
        }
        Ok(Err(err)) => state.show_toast(weak, &format!("Ошибка: {err}")),
        Err(_) => {}
    }
}
