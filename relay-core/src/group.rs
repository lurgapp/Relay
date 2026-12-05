use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;

use crate::error::{RelayError, Result};
use crate::models::{GroupInfo, LEGACY_V1_CAPABILITIES, LOCAL_CAPABILITIES};

pub const GROUP_QR_PREFIX: &str = "relay://group?";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGroupQr {
    pub version: u32,
    pub group_id_bytes: [u8; 16],
    pub group_id: String,
    pub group_key: [u8; 32],
    pub name: String,
    pub creator_id: Option<String>,
    pub capabilities: u32,
}

pub fn normalize_group_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(RelayError::invalid("group name must not be empty"));
    }
    if trimmed.chars().count() > 64 {
        return Err(RelayError::invalid(
            "group name must be 64 characters or fewer",
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(RelayError::invalid(
            "group name contains control characters",
        ));
    }
    Ok(trimmed.to_string())
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let ch = *byte;
        if ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.' | b'~') {
            out.push(ch as char);
        } else {
            out.push('%');
            out.push_str(&format!("{ch:02X}"));
        }
    }
    out
}

pub fn percent_decode(input: &str) -> Result<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(RelayError::invalid("malformed percent-encoding in URI"));
                }
                let hi = hex_nibble(bytes[i + 1])?;
                let lo = hex_nibble(bytes[i + 2])?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| RelayError::invalid("invalid UTF-8 in group URI"))
}

fn hex_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(RelayError::invalid("invalid hex digit in percent-encoding")),
    }
}

pub fn build_group_qr(group: &GroupInfo) -> Result<String> {
    build_group_qr_with_creator(group, None)
}

pub fn build_group_qr_with_creator(group: &GroupInfo, creator_id: Option<&str>) -> Result<String> {
    if group.group_key.len() != 32 {
        return Err(RelayError::invalid("group key must be 32 bytes"));
    }
    let id_bytes = decode_group_id_hex(&group.group_id)?;
    let key_b64 = URL_SAFE_NO_PAD.encode(&group.group_key);
    let name_enc = percent_encode(&group.name);
    let cap = if group.capabilities != 0 {
        group.capabilities
    } else {
        LOCAL_CAPABILITIES
    };
    let mut uri = format!(
        "{GROUP_QR_PREFIX}v=2&id={}&key={}&name={}&cap={}",
        hex::encode(id_bytes),
        key_b64,
        name_enc,
        cap
    );
    if let Some(creator) = creator_id {
        if let Ok(bytes) = hex::decode(creator.trim()) {
            if bytes.len() == 32 {
                uri.push_str("&creator=");
                uri.push_str(&hex::encode(bytes));
            }
        }
    }
    Ok(uri)
}

pub fn parse_group_qr(payload: &str) -> Result<ParsedGroupQr> {
    let trimmed = payload.trim();
    let query = trimmed
        .strip_prefix(GROUP_QR_PREFIX)
        .ok_or_else(|| RelayError::invalid("not a Relay group QR payload"))?;
    if query.len() > 2048 {
        return Err(RelayError::invalid("group QR payload is too large"));
    }

    let mut v_param: Option<&str> = None;
    let mut id_param: Option<&str> = None;
    let mut key_param: Option<&str> = None;
    let mut name_param: Option<&str> = None;
    let mut creator_param: Option<&str> = None;
    let mut cap_param: Option<&str> = None;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair
            .split_once('=')
            .ok_or_else(|| RelayError::invalid("malformed query parameter in group QR"))?;
        match k {
            "v" => v_param = Some(v),
            "id" => id_param = Some(v),
            "key" => key_param = Some(v),
            "name" => name_param = Some(v),
            "creator" => creator_param = Some(v),
            "cap" => cap_param = Some(v),
            _ => {}
        }
    }

    let version: u32 = match v_param {
        None => 1,
        Some(raw) => raw
            .trim()
            .parse::<u32>()
            .map_err(|_| RelayError::invalid("Требуется обновить Relay"))?,
    };
    if version == 0 || version > 2 {
        return Err(RelayError::invalid("Требуется обновить Relay"));
    }

    let id_raw = id_param.ok_or_else(|| RelayError::invalid("group QR is missing id"))?;
    let key_raw = key_param.ok_or_else(|| RelayError::invalid("group QR is missing key"))?;
    let name_raw = name_param.ok_or_else(|| RelayError::invalid("group QR is missing name"))?;

    let group_id_bytes = decode_group_id_hex(id_raw)?;
    let group_id = hex::encode(group_id_bytes);

    let key_unquoted = percent_decode(key_raw)?;
    let key_clean = key_unquoted.trim().trim_end_matches('=');
    let key_vec = URL_SAFE_NO_PAD
        .decode(key_clean)
        .or_else(|_| STANDARD_NO_PAD.decode(key_clean))
        .map_err(|_| RelayError::invalid("group QR key is not valid base64"))?;
    let group_key: [u8; 32] = key_vec
        .try_into()
        .map_err(|_| RelayError::invalid("group QR key must be 32 bytes"))?;

    let decoded_name = percent_decode(name_raw)?;
    let name = normalize_group_name(&decoded_name)?;

    let creator_id = match creator_param {
        Some(raw) if !raw.trim().is_empty() => {
            let bytes = hex::decode(raw.trim())
                .map_err(|_| RelayError::invalid("group QR creator id must be hex"))?;
            if bytes.len() != 32 {
                return Err(RelayError::invalid("group QR creator id must be 32 bytes"));
            }
            Some(hex::encode(bytes))
        }
        _ => None,
    };

    let capabilities = match cap_param {
        Some(c) => c
            .trim()
            .parse::<u32>()
            .map_err(|_| RelayError::invalid("group QR capabilities is invalid"))?,
        None if version == 1 => LEGACY_V1_CAPABILITIES,
        None => LOCAL_CAPABILITIES,
    };

    Ok(ParsedGroupQr {
        version,
        group_id_bytes,
        group_id,
        group_key,
        name,
        creator_id,
        capabilities,
    })
}

pub fn decode_group_id_hex(group_id: &str) -> Result<[u8; 16]> {
    let clean = group_id.trim();
    let bytes =
        hex::decode(clean).map_err(|_| RelayError::invalid("group_id must be valid hex"))?;
    bytes
        .try_into()
        .map_err(|_| RelayError::invalid("group_id must be 16 bytes (32 hex chars)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_qr_roundtrip_with_unicode_and_special_chars() {
        let info = GroupInfo {
            group_id: "0123456789abcdef0123456789abcdef".to_string(),
            name: "Поход & Экипаж #1 (2026)!".to_string(),
            group_key: vec![0xAB; 32],
            created_at: 1_700_000_000_000,
            capabilities: LOCAL_CAPABILITIES,
        };
        let uri = build_group_qr(&info).unwrap();
        assert!(uri.starts_with("relay://group?v=2&id="));
        assert!(uri.contains("&key="));
        assert!(uri.contains("&name="));

        let parsed = parse_group_qr(&uri).unwrap();
        assert_eq!(parsed.version, 2);
        assert_eq!(parsed.group_id, info.group_id);
        assert_eq!(parsed.group_key, [0xAB; 32]);
        assert_eq!(parsed.name, info.name);
        assert_eq!(parsed.capabilities, LOCAL_CAPABILITIES);
    }

    #[test]
    fn group_qr_accepts_standard_base64_and_param_reordering() {
        use base64::engine::general_purpose::STANDARD;
        let key = [42u8; 32];
        let b64 = STANDARD.encode(key);
        let uri = format!(
            "relay://group?name=%D0%A2%D0%B5%D1%81%D1%82&key={}&id=ABCDEF0123456789ABCDEF0123456789",
            percent_encode(&b64)
        );
        let parsed = parse_group_qr(&uri).unwrap();
        assert_eq!(parsed.group_id, "abcdef0123456789abcdef0123456789");
        assert_eq!(parsed.group_key, key);
        assert_eq!(parsed.name, "Тест");
    }

    #[test]
    fn group_qr_rejects_invalid_payloads() {
        assert!(parse_group_qr("relay://id/v1/abc").is_err());
        assert!(parse_group_qr("relay://group?id=1234&key=AAAA&name=Test").is_err());
        assert!(parse_group_qr(
            "relay://group?id=0123456789abcdef0123456789abcdef&key=short&name=Test"
        )
        .is_err());
    }
}
