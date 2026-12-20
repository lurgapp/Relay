use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use slint::{CloseRequestResponse, ComponentHandle};
use tokio::sync::mpsc::UnboundedSender;

use crate::backend::AppCommand;
use crate::{MainWindow, MessageItem};

pub fn wire_callbacks(
    ui: &MainWindow,
    tx: UnboundedSender<AppCommand>,
    close_to_tray: Arc<AtomicBool>,
) {
    macro_rules! on {
        ($method:ident, $cmd:expr) => {{
            let tx = tx.clone();
            ui.$method(move || {
                let _ = tx.send($cmd);
            });
        }};
    }

    {
        let tx = tx.clone();
        ui.on_onboarding_start(move |name| {
            let _ = tx.send(AppCommand::OnboardingStart(name.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_select_chat(move |id| {
            let _ = tx.send(AppCommand::SelectChat(id.to_string()));
        });
    }
    on!(on_close_chat, AppCommand::CloseChat);
    {
        let tx = tx.clone();
        ui.on_search_changed(move |q| {
            let _ = tx.send(AppCommand::SearchChanged(q.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_filter_changed(move |f| {
            let _ = tx.send(AppCommand::FilterChanged(f));
        });
    }
    {
        let tx = tx.clone();
        ui.on_send_message(move |text| {
            let _ = tx.send(AppCommand::SendMessage(text.to_string()));
        });
    }
    on!(on_attach_file, AppCommand::AttachFile);
    {
        let tx = tx.clone();
        ui.on_reply_to_message(move |msg: MessageItem| {
            let preview = if !msg.text.is_empty() {
                msg.text.to_string()
            } else if !msg.media_name.is_empty() {
                msg.media_name.to_string()
            } else {
                "Сообщение".to_string()
            };
            let _ = tx.send(AppCommand::SetReply {
                id: msg.id.to_string(),
                sender: msg.sender_name.to_string(),
                preview,
            });
        });
    }
    on!(on_cancel_reply, AppCommand::CancelReply);
    {
        let tx = tx.clone();
        ui.on_copy_text(move |t| {
            let _ = tx.send(AppCommand::CopyText(t.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_open_media(move |p| {
            let _ = tx.send(AppCommand::OpenMedia(p.to_string()));
        });
    }
    on!(on_viewer_close, AppCommand::ViewerClose);
    on!(on_viewer_prev, AppCommand::ViewerPrev);
    on!(on_viewer_next, AppCommand::ViewerNext);
    on!(on_viewer_toggle_play, AppCommand::ViewerTogglePlay);
    {
        let tx = tx.clone();
        ui.on_viewer_seek(move |f| {
            let _ = tx.send(AppCommand::ViewerSeek(f));
        });
    }
    {
        let tx = tx.clone();
        ui.on_viewer_seek_delta(move |d| {
            let _ = tx.send(AppCommand::ViewerSeekDelta(d as f64));
        });
    }
    on!(on_viewer_toggle_mute, AppCommand::ViewerToggleMute);
    on!(on_viewer_save, AppCommand::ViewerSave);
    on!(on_viewer_open_external, AppCommand::ViewerOpenExternal);
    {
        let tx = tx.clone();
        ui.on_revoke_message(move |id| {
            let _ = tx.send(AppCommand::RevokeMessage(id.to_string()));
        });
    }
    on!(on_open_my_qr, AppCommand::OpenMyQr);
    on!(on_open_group_qr, AppCommand::OpenGroupQr);
    on!(on_open_diagnostics, AppCommand::OpenDiagnostics);
    {
        let tx = tx.clone();
        ui.on_connect_peer(move |addr| {
            let _ = tx.send(AppCommand::ConnectPeer(addr.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_create_group(move |name| {
            let _ = tx.send(AppCommand::CreateGroup(name.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_submit_qr(move |payload| {
            let _ = tx.send(AppCommand::SubmitQr(payload.to_string()));
        });
    }
    {
        let tx = tx.clone();
        ui.on_set_auto_delete(move |sec| {
            let _ = tx.send(AppCommand::SetAutoDelete(sec));
        });
    }
    on!(on_confirm_delete_chat, AppCommand::DeleteSelectedChat);
    on!(on_confirm_leave_group, AppCommand::LeaveSelectedGroup);
    on!(on_confirm_wipe, AppCommand::WipeAll);
    {
        let tx = tx.clone();
        ui.on_save_nickname(move |name| {
            let _ = tx.send(AppCommand::SaveNickname(name.to_string()));
        });
    }
    on!(on_copy_fingerprint, AppCommand::CopyFingerprint);
    on!(on_copy_qr_payload, AppCommand::CopyQrPayload);
    on!(on_rotate_keys, AppCommand::RotateKeys);
    {
        let tx = tx.clone();
        ui.on_toggle_relay(move |v| {
            let _ = tx.send(AppCommand::ToggleRelay(v));
        });
    }
    {
        let tx = tx.clone();
        ui.on_toggle_broadcast(move |v| {
            let _ = tx.send(AppCommand::ToggleBroadcast(v));
        });
    }
    {
        let tx = tx.clone();
        ui.on_toggle_ack(move |v| {
            let _ = tx.send(AppCommand::ToggleAck(v));
        });
    }
    {
        let tx = tx.clone();
        let tray_flag = Arc::clone(&close_to_tray);
        ui.on_toggle_tray(move |v| {
            tray_flag.store(v, Ordering::Relaxed);
            let _ = tx.send(AppCommand::ToggleTray(v));
        });
    }
    {
        let tx = tx.clone();
        ui.on_set_theme_mode(move |m| {
            let _ = tx.send(AppCommand::SetTheme(m));
        });
    }
    on!(on_check_updates, AppCommand::CheckUpdates);
    on!(on_open_update, AppCommand::OpenUpdateUrl);
    on!(on_clear_relay_pool, AppCommand::ClearRelayPool);

    let weak_close = ui.as_weak();
    ui.window().on_close_requested(move || {
        if close_to_tray.load(Ordering::Relaxed) {
            if let Some(win) = weak_close.upgrade() {
                let _ = win.hide();
            }
            CloseRequestResponse::KeepWindowShown
        } else {
            CloseRequestResponse::HideWindow
        }
    });
}
