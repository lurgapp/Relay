#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod config;
mod format;
mod keyring;
mod qr;
mod service;
mod transport;
mod ui_wire;

use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Arc;

use relay_core::{EngineEvents, RelayEngine};
use slint::ComponentHandle;
use tokio::sync::mpsc;

use backend::{run_backend_loop, AppCommand, AppState};
use config::DesktopConfig;
use service::tray::{init_tray, TrayAction, TrayState};
use transport::ble::BleTransport;
use transport::LanTransport;

slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,relay=info"),
    )
    .init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("relay-desktop-rt")
        .build()?;

    let config = DesktopConfig::load();
    let data_dir = DesktopConfig::data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let crash_log = data_dir.join("crash.log");
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::capture();
        let entry = format!(
            "[{}] PANIC: {info}\n{bt}\n\n",
            chrono::Local::now().to_rfc3339()
        );
        log::error!("{entry}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&crash_log)
        {
            use std::io::Write;
            let _ = f.write_all(entry.as_bytes());
        }
    }));

    let db_path = data_dir.join("relay.db");
    let media_dir = data_dir.join("media");

    let master = runtime
        .block_on(keyring::load_or_create_master_key(&data_dir))
        .map_err(|e| format!("Keyring/storage init failed: {e}"))?;

    // Keep Tokio reactor context on the UI thread for consistent async integration.
    let rt_guard = runtime.enter();

    let engine = RelayEngine::open(
        db_path.to_string_lossy().to_string(),
        media_dir.to_string_lossy().to_string(),
        master.key,
    )?;
    engine.set_relay_enabled(config.relay_enabled);
    engine.set_broadcast_visible(config.broadcast_visible);
    engine.set_ack_enabled(config.ack_enabled);

    let args: Vec<String> = std::env::args().collect();
    let connect_arg: Option<std::net::SocketAddr> = args
        .windows(2)
        .find(|w| w[0] == "--connect")
        .and_then(|w| w[1].parse().ok());
    let start_minimized = args.iter().any(|a| a == "--minimized");

    let ui = MainWindow::new()?;
    ui.window().set_size(slint::LogicalSize::new(1080.0, 720.0));
    log::info!(
        "Slint window ready: scale_factor={} size={}x{} backend={}",
        ui.window().scale_factor(),
        ui.window().size().width,
        ui.window().size().height,
        std::env::var("SLINT_BACKEND").unwrap_or_else(|_| "auto(winit)".into()),
    );
    ui.global::<Theme>().set_mode(config.theme_mode);
    ui.set_theme_mode(config.theme_mode);
    ui.set_relay_enabled(config.relay_enabled);
    ui.set_broadcast_visible(config.broadcast_visible);
    ui.set_ack_enabled(config.ack_enabled);
    ui.set_close_to_tray(config.close_to_tray);
    ui.set_keyring_backend(master.backend_label.clone().into());
    ui.set_app_version(service::updates::CURRENT_VERSION.into());

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<AppCommand>();
    let (events_tx, events_rx) = mpsc::unbounded_channel::<EngineEvents>();
    let (refresh_tx, refresh_rx) = mpsc::unbounded_channel::<()>();
    let (tray_tx, mut tray_rx) = mpsc::unbounded_channel::<TrayAction>();

    let close_to_tray = Arc::new(AtomicBool::new(config.close_to_tray));
    let tray_unread = Arc::new(AtomicUsize::new(0));
    let tray_peers = Arc::new(AtomicUsize::new(0));

    let transport = LanTransport::new(
        Arc::clone(&engine),
        config.lan_port,
        config.discovery_port,
        events_tx.clone(),
        refresh_tx.clone(),
    );
    let ble = BleTransport::new(
        Arc::clone(&engine),
        events_tx,
        refresh_tx.clone(),
        Arc::clone(&transport.outbound_notify),
    );

    ui_wire::wire_callbacks(&ui, cmd_tx, close_to_tray);

    // On Windows, Shell_NotifyIconW requires the tray icon to be created on the
    // main UI thread that pumps the Win32 message loop (managed by winit/Slint).
    let _tray_handle = init_tray(TrayState {
        unread: Arc::clone(&tray_unread),
        peers: Arc::clone(&tray_peers),
        actions: tray_tx,
    });

    let weak_tray = ui.as_weak();
    let weak_backend = ui.as_weak();
    let state = AppState {
        engine: Arc::clone(&engine),
        transport: transport.clone(),
        ble: ble.clone(),
        config,
        keyring_backend: master.backend_label,
        selected_chat_id: None,
        search_query: String::new(),
        active_filter: 0,
        reply_to_id: None,
        cached_fingerprint: String::new(),
        cached_qr_payload: String::new(),
        pending_texts: Vec::new(),
        tray_unread: Arc::clone(&tray_unread),
        tray_peers: Arc::clone(&tray_peers),
        update_url: Arc::new(std::sync::Mutex::new(String::new())),
        viewer: Default::default(),
        thumbs: Default::default(),
        refresh_tx,
    };

    let ble_shutdown = ble.clone();
    runtime.spawn(async move {
        transport.clone().start();
        ble.start();
        if let Some(addr) = connect_arg {
            log::info!("Auto-connecting to peer {addr} from --connect");
            transport.connect_address(addr);
        }
        run_backend_loop(state, weak_backend, cmd_rx, events_rx, refresh_rx).await;
    });

    runtime.spawn(async move {
        while let Some(action) = tray_rx.recv().await {
            match action {
                TrayAction::ShowWindow => {
                    let _ = weak_tray.upgrade_in_event_loop(|win| {
                        let _ = win.show();
                    });
                }
                TrayAction::Quit => {
                    let _ = slint::quit_event_loop();
                    break;
                }
            }
        }
    });

    if !start_minimized || _tray_handle.is_none() {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    drop(_tray_handle);
    drop(rt_guard);
    let _ = runtime.block_on(tokio::time::timeout(
        std::time::Duration::from_secs(2),
        ble_shutdown.shutdown(),
    ));
    Ok(())
}
