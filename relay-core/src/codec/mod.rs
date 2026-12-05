use crate::error::{RelayError, Result};

/// Standard Protobuf-compatible binary wire types (TLV).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WireType {
    Varint = 0,
    Fixed64 = 1,
    LengthDelimited = 2,
    Fixed32 = 5,
}

impl WireType {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Varint),
            1 => Ok(Self::Fixed64),
            2 => Ok(Self::LengthDelimited),
            5 => Ok(Self::Fixed32),
            _ => Err(RelayError::protocol(format!("unknown TLV wire type {v}"))),
        }
    }
}

pub fn varint_len(mut value: u64) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

pub fn zigzag_encode(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

pub fn zigzag_decode(value: u64) -> i64 {
    ((value >> 1) as i64) ^ (-((value & 1) as i64))
}

#[derive(Default)]
pub struct TlvWriter {
    buf: Vec<u8>,
}

impl TlvWriter {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    pub fn write_raw_varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.buf.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    pub fn write_tag(&mut self, field: u32, wire_type: WireType) {
        debug_assert!(field > 0);
        let key = ((field as u64) << 3) | (wire_type as u64);
        self.write_raw_varint(key);
    }

    pub fn write_varint(&mut self, field: u32, value: u64) {
        self.write_tag(field, WireType::Varint);
        self.write_raw_varint(value);
    }

    pub fn write_u8(&mut self, field: u32, value: u8) {
        self.write_varint(field, value as u64);
    }

    pub fn write_u32(&mut self, field: u32, value: u32) {
        self.write_varint(field, value as u64);
    }

    pub fn write_u64(&mut self, field: u32, value: u64) {
        self.write_varint(field, value);
    }

    pub fn write_i64(&mut self, field: u32, value: i64) {
        self.write_varint(field, zigzag_encode(value));
    }

    pub fn write_bool(&mut self, field: u32, value: bool) {
        self.write_varint(field, u64::from(value));
    }

    pub fn write_bytes(&mut self, field: u32, bytes: &[u8]) {
        self.write_tag(field, WireType::LengthDelimited);
        self.write_raw_varint(bytes.len() as u64);
        self.buf.extend_from_slice(bytes);
    }

    pub fn write_str(&mut self, field: u32, s: &str) {
        self.write_bytes(field, s.as_bytes());
    }

    pub fn write_optional_u32(&mut self, field: u32, value: Option<u32>) {
        if let Some(v) = value {
            self.write_u32(field, v);
        }
    }

    pub fn write_optional_i64(&mut self, field: u32, value: Option<i64>) {
        if let Some(v) = value {
            self.write_i64(field, v);
        }
    }

    pub fn write_optional_str(&mut self, field: u32, value: Option<&str>) {
        if let Some(s) = value {
            self.write_str(field, s);
        }
    }

    pub fn write_optional_bytes(&mut self, field: u32, value: Option<&[u8]>) {
        if let Some(b) = value {
            self.write_bytes(field, b);
        }
    }

    pub fn write_repeated_str(&mut self, field: u32, items: &[String]) {
        for item in items {
            self.write_str(field, item);
        }
    }
}

pub struct TlvReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> TlvReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn is_eof(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub fn read_raw_varint(&mut self) -> Result<u64> {
        let mut out = 0u64;
        let mut shift = 0u32;
        for _ in 0..10 {
            if self.pos >= self.buf.len() {
                return Err(RelayError::protocol("truncated TLV varint"));
            }
            let b = self.buf[self.pos];
            self.pos += 1;
            if shift == 63 && b > 1 {
                return Err(RelayError::protocol("TLV varint overflow"));
            }
            out |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                return Ok(out);
            }
            shift += 7;
        }
        Err(RelayError::protocol("TLV varint exceeds 10 bytes"))
    }

    pub fn next_field(&mut self) -> Result<Option<(u32, WireType)>> {
        if self.is_eof() {
            return Ok(None);
        }
        let key = self.read_raw_varint()?;
        let field = u32::try_from(key >> 3)
            .map_err(|_| RelayError::protocol("TLV field number overflow"))?;
        if field == 0 {
            return Err(RelayError::protocol("invalid TLV field number 0"));
        }
        let wt = WireType::from_u8((key & 0x07) as u8)?;
        Ok(Some((field, wt)))
    }

    pub fn expect_wire(&self, got: WireType, expected: WireType) -> Result<()> {
        if got != expected {
            return Err(RelayError::protocol("TLV wire type mismatch"));
        }
        Ok(())
    }

    pub fn read_varint(&mut self, wt: WireType) -> Result<u64> {
        self.expect_wire(wt, WireType::Varint)?;
        self.read_raw_varint()
    }

    pub fn read_u8(&mut self, wt: WireType) -> Result<u8> {
        let v = self.read_varint(wt)?;
        u8::try_from(v).map_err(|_| RelayError::protocol("TLV u8 overflow"))
    }

    pub fn read_u32(&mut self, wt: WireType) -> Result<u32> {
        let v = self.read_varint(wt)?;
        u32::try_from(v).map_err(|_| RelayError::protocol("TLV u32 overflow"))
    }

    pub fn read_u64(&mut self, wt: WireType) -> Result<u64> {
        self.read_varint(wt)
    }

    pub fn read_i64(&mut self, wt: WireType) -> Result<i64> {
        let v = self.read_varint(wt)?;
        Ok(zigzag_decode(v))
    }

    pub fn read_bool(&mut self, wt: WireType) -> Result<bool> {
        Ok(self.read_varint(wt)? != 0)
    }

    pub fn read_bytes(&mut self, wt: WireType) -> Result<&'a [u8]> {
        self.expect_wire(wt, WireType::LengthDelimited)?;
        let len = self.read_raw_varint()?;
        let len = usize::try_from(len)
            .map_err(|_| RelayError::protocol("TLV length exceeds addressable memory"))?;
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| RelayError::protocol("TLV length overflow"))?;
        if end > self.buf.len() {
            return Err(RelayError::protocol("truncated TLV length-delimited field"));
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn read_str(&mut self, wt: WireType) -> Result<String> {
        let bytes = self.read_bytes(wt)?;
        std::str::from_utf8(bytes)
            .map(|s| s.to_string())
            .map_err(|_| RelayError::protocol("invalid UTF-8 in TLV string"))
    }

    pub fn read_fixed_bytes<const N: usize>(&mut self, wt: WireType) -> Result<[u8; N]> {
        let bytes = self.read_bytes(wt)?;
        bytes
            .try_into()
            .map_err(|_| RelayError::protocol(format!("expected {N} bytes in TLV field")))
    }

    /// Safely skip any unknown field by its wire type so older clients never
    /// choke on fields added by newer protocol versions.
    pub fn skip_field(&mut self, wt: WireType) -> Result<()> {
        match wt {
            WireType::Varint => {
                let _ = self.read_raw_varint()?;
            }
            WireType::Fixed64 => {
                let end = self
                    .pos
                    .checked_add(8)
                    .ok_or_else(|| RelayError::protocol("TLV skip overflow"))?;
                if end > self.buf.len() {
                    return Err(RelayError::protocol("truncated TLV fixed64"));
                }
                self.pos = end;
            }
            WireType::LengthDelimited => {
                let _ = self.read_bytes(WireType::LengthDelimited)?;
            }
            WireType::Fixed32 => {
                let end = self
                    .pos
                    .checked_add(4)
                    .ok_or_else(|| RelayError::protocol("TLV skip overflow"))?;
                if end > self.buf.len() {
                    return Err(RelayError::protocol("truncated TLV fixed32"));
                }
                self.pos = end;
            }
        }
        Ok(())
    }
}

pub mod backup_codec;
pub mod backup_items_codec;
pub mod cert_codec;
pub mod envelope_codec;
pub mod group_codec;
pub mod wire_codec;
