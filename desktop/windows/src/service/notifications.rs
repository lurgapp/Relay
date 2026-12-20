/// Sends a native Windows 10/11 Toast notification via `winrt-notification`.
pub fn notify_message(sender: &str, body: &str) {
    let summary = format!("Relay • {sender}");
    let text: String = if body.trim().is_empty() {
        "Новое сообщение".to_string()
    } else {
        body.chars().take(180).collect()
    };

    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(move || {
            use winrt_notification::{Duration, Sound, Toast};
            // Uses PowerShell's registered AUMID when no custom Start Menu AUMID is present;
            // Windows displays the toast immediately in Action Center even for portable builds.
            let result = Toast::new(Toast::POWERSHELL_APP_ID)
                .title(&summary)
                .text1(&text)
                .sound(Some(Sound::Default))
                .duration(Duration::Short)
                .show();
            if let Err(err) = result {
                log::debug!("Windows toast notification failed: {err}");
            }
        });
    }

    #[cfg(not(windows))]
    {
        let _ = (summary, text);
    }
}
