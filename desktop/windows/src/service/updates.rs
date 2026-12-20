use std::process::Command;

use serde::Deserialize;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const UPDATE_MANIFEST_URL: &str = "https://relay.lurg.pro/desktop-update.json";
const GITHUB_RELEASES_URL: &str = "https://api.github.com/repos/lurgapp/Relay/releases/latest";
const DEFAULT_RELEASE_PAGE: &str = "https://github.com/lurgapp/Relay/releases";

#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    UpToDate,
    Available {
        version: String,
        url: String,
        summary: String,
    },
    Error(String),
}

#[derive(Deserialize)]
struct SiteManifest {
    version_name: String,
    github_url: Option<String>,
    changelog: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: Option<String>,
    body: Option<String>,
}

pub async fn check_for_updates() -> UpdateCheckOutcome {
    tokio::task::spawn_blocking(check_blocking)
        .await
        .unwrap_or_else(|_| UpdateCheckOutcome::Error("Внутренняя ошибка проверки".into()))
}

fn check_blocking() -> UpdateCheckOutcome {
    if let Some(body) = fetch_json(UPDATE_MANIFEST_URL) {
        if let Ok(m) = serde_json::from_str::<SiteManifest>(&body) {
            return compare_version(
                &m.version_name,
                m.github_url.unwrap_or_else(|| DEFAULT_RELEASE_PAGE.into()),
                m.changelog
                    .and_then(|c| c.into_iter().next())
                    .map(|s| s.replace("**", "").replace('`', ""))
                    .unwrap_or_default(),
            );
        }
    }

    if let Some(body) = fetch_json(GITHUB_RELEASES_URL) {
        if let Ok(r) = serde_json::from_str::<GithubRelease>(&body) {
            let ver = r
                .tag_name
                .trim_start_matches("desktop-windows-v")
                .trim_start_matches("windows-v")
                .trim_start_matches("desktop-linux-v")
                .trim_start_matches('v')
                .to_string();
            let first_line = r
                .body
                .unwrap_or_default()
                .lines()
                .find(|l| l.trim().starts_with("- "))
                .map(|l| l.trim().trim_start_matches("- ").to_string())
                .unwrap_or_default();
            return compare_version(
                &ver,
                r.html_url.unwrap_or_else(|| DEFAULT_RELEASE_PAGE.into()),
                first_line,
            );
        }
    }

    UpdateCheckOutcome::Error("Нет соединения с сервером обновлений".into())
}

fn fetch_json(url: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Prefer built-in curl.exe (present on Windows 10 1803+ and Windows 11) with no console flash.
        let out = Command::new("curl.exe")
            .args([
                "-fsSL",
                "--max-time",
                "8",
                "-H",
                "User-Agent: relay-desktop-windows",
                url,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            return String::from_utf8(out.stdout).ok();
        }
        None
    }

    #[cfg(not(windows))]
    {
        let out = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "8",
                "-H",
                "User-Agent: relay-desktop-windows",
                url,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout).ok()
    }
}

fn compare_version(remote: &str, url: String, summary: String) -> UpdateCheckOutcome {
    if is_newer(remote, CURRENT_VERSION) {
        UpdateCheckOutcome::Available {
            version: remote.to_string(),
            url,
            summary,
        }
    } else {
        UpdateCheckOutcome::UpToDate
    }
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let mut parts = v
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_newer(remote: &str, local: &str) -> bool {
    parse_semver(remote) > parse_semver(local)
}

pub fn open_url(url: &str) {
    let _ = open::that_detached(url);
}
