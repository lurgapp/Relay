use notify_rust::{Notification, Timeout};

/// Sends a native desktop notification via D-Bus (`org.freedesktop.Notifications`).
pub fn notify_message(sender: &str, body: &str) {
    let summary = format!("Relay • {sender}");
    let text = if body.trim().is_empty() {
        "Новое сообщение".to_string()
    } else {
        body.chars().take(180).collect()
    };

    tokio::task::spawn_blocking(move || {
        let result = Notification::new()
            .appname("Relay")
            .summary(&summary)
            .body(&text)
            .icon("relay")
            .timeout(Timeout::Milliseconds(5000))
            .show();
        if let Err(err) = result {
            log::debug!("Desktop notification failed: {err}");
        }
    });
}
