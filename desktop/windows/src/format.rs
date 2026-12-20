use chrono::{Local, TimeZone};

pub fn format_clock(timestamp_ms: i64) -> String {
    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_chat_time(timestamp_ms: i64) -> String {
    if timestamp_ms <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_millis_opt(timestamp_ms).single() else {
        return String::new();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("%H:%M").to_string()
    } else {
        dt.format("%d.%m").to_string()
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} Б")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} КБ", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => "?".to_string(),
        [one] => one.chars().take(1).collect::<String>().to_uppercase(),
        [first, second, ..] => {
            let mut s = first.chars().take(1).collect::<String>();
            s.extend(second.chars().take(1));
            s.to_uppercase()
        }
    }
}

pub fn color_index(id: &str) -> i32 {
    let mut hash: u32 = 2166136261;
    for b in id.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    (hash % 6) as i32
}

pub fn node_word(count: i32) -> &'static str {
    let m10 = count.abs() % 10;
    let m100 = count.abs() % 100;
    if m10 == 1 && m100 != 11 {
        "узел"
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        "узла"
    } else {
        "узлов"
    }
}

pub fn node_label(count: i32) -> String {
    format!("{count} {} рядом", node_word(count))
}

pub fn radius_label(count: i32) -> String {
    format!("{count} {} в радиусе 2 прыжков", node_word(count))
}

pub fn participant_label(count: i32) -> String {
    let m10 = count.abs() % 10;
    let m100 = count.abs() % 100;
    let word = if m10 == 1 && m100 != 11 {
        "участник"
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        "участника"
    } else {
        "участников"
    };
    format!("{count} {word}")
}

pub fn clean_fingerprint(fp: &str) -> String {
    fp.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

pub fn short_fingerprint(fp: &str) -> String {
    let clean = clean_fingerprint(fp);
    if clean.len() >= 14 {
        format!("ed25519: {}...{}", &clean[..8], &clean[clean.len() - 6..])
    } else {
        "ed25519: …".to_string()
    }
}

pub fn format_auto_delete_short(sec: Option<u32>) -> String {
    match sec {
        None | Some(0) => String::new(),
        Some(s) if s < 60 => format!("{s}с"),
        Some(s) if s < 3600 => format!("{}м", s / 60),
        Some(s) if s < 86_400 => format!("{}ч", s / 3600),
        Some(s) => format!("{}д", s / 86_400),
    }
}
