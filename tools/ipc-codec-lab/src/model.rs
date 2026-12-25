use crate::Result;

pub const VERSION: u32 = 2;
pub const UTF16_CAP: u64 = 1;
pub const SUGGEST_CAP: u64 = 2;
pub const KNOWN_CAPS: u64 = UTF16_CAP | SUGGEST_CAP;
pub const KEY: u32 = 1;
pub const UPDATE: u32 = 2;
pub const SUGGEST: u32 = 3;
pub const CANCEL: u32 = 4;
pub const CLOSE: u32 = 5;
pub const HELLO: u32 = 6;
pub const MAX_FRAME: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextMode {
    Utf8,
    Utf16Bytes,
    Utf16Units,
}
impl TextMode {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "utf8" => Ok(Self::Utf8),
            "utf16-bytes" => Ok(Self::Utf16Bytes),
            "utf16-units" => Ok(Self::Utf16Units),
            _ => Err(format!("unknown text mode: {s}").into()),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "utf8",
            Self::Utf16Bytes => "utf16-bytes",
            Self::Utf16Units => "utf16-units",
        }
    }
    pub fn code(self) -> u32 {
        match self {
            Self::Utf8 => 0,
            Self::Utf16Bytes => 1,
            Self::Utf16Units => 2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub utf8: String,
    pub utf16: Vec<u16>,
}
impl Text {
    pub fn new(s: impl Into<String>) -> Self {
        let utf8 = s.into();
        let utf16 = utf8.encode_utf16().collect();
        Self { utf8, utf16 }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidate {
    pub label: Text,
    pub text: Text,
    pub comment: Text,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub version: u32,
    pub kind: u32,
    pub session: u64,
    pub seq: u64,
    pub cancel: u64,
    pub applied: u64,
    pub revision: u64,
    pub stream: u64,
    pub key: u32,
    pub modifiers: u32,
    pub handled: bool,
    pub text: Text,
    pub commit: Text,
    pub candidates: Vec<Candidate>,
    pub cursor: u32,
    pub capabilities: u64,
    pub chunk_offset: u32,
    pub final_chunk: bool,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            version: VERSION,
            kind: KEY,
            session: 1,
            seq: 1 << 40,
            cancel: 0,
            applied: 0,
            revision: 1,
            stream: 0,
            key: 0x61,
            modifiers: 0,
            handled: false,
            text: Text::default(),
            commit: Text::default(),
            candidates: Vec::new(),
            cursor: 0,
            capabilities: 0,
            chunk_offset: 0,
            final_chunk: false,
        }
    }
}
impl Frame {
    pub fn validate(&self) -> Result<()> {
        if self.session == 0 || self.candidates.len() > 1024 || !(1..=6).contains(&self.kind) {
            return Err("invalid identity, kind or candidate count".into());
        }
        let text = &self.text.utf16;
        let p = self.cursor as usize;
        if p > text.len()
            || (p > 0
                && p < text.len()
                && (0xd800..=0xdbff).contains(&text[p - 1])
                && (0xdc00..=0xdfff).contains(&text[p]))
        {
            return Err("invalid UTF-16 cursor".into());
        }
        Ok(())
    }
}

pub fn negotiate(min: u32, max: u32, remote_caps: u64) -> Result<(u32, u64)> {
    let chosen = max.min(VERSION);
    if min == 0 || min > chosen || max < 1 {
        return Err("no common protocol version".into());
    }
    Ok((
        chosen,
        if chosen >= 2 {
            remote_caps & KNOWN_CAPS
        } else {
            0
        },
    ))
}

pub fn negotiated_text(preferred: TextMode, version: u32, caps: u64) -> TextMode {
    if version >= 2 && caps & UTF16_CAP != 0 {
        preferred
    } else {
        TextMode::Utf8
    }
}

/// Maps only Unicode scalar boundaries; byte offsets inside UTF-8 are invalid.
pub fn offsets(s: &str) -> Vec<(usize, usize)> {
    let mut units = 0;
    let mut map = Vec::new();
    for (byte, c) in s.char_indices() {
        map.push((byte, units));
        units += c.len_utf16();
    }
    map.push((s.len(), units));
    map
}

pub fn samples() -> Vec<(String, Frame)> {
    let mut out = vec![("key".into(), Frame::default())];
    let mut update = Frame {
        kind: UPDATE,
        handled: true,
        ..Default::default()
    };
    out.push(("empty-update".into(), update.clone()));
    update.text = Text::new("你好😀拼音");
    update.commit = Text::new("已提交");
    update.cursor = update.text.utf16.len() as u32;
    out.push(("text-update".into(), update.clone()));
    for count in [5, 10, 50] {
        let mut f = update.clone();
        f.candidates = (0..count)
            .map(|i| Candidate {
                label: Text::new((i + 1).to_string()),
                text: Text::new(format!("候选{i}😀")),
                comment: Text::new("注释 pinyin"),
            })
            .collect();
        out.push((format!("candidates-{count}"), f));
    }
    for count in [32, 1024, 8192] {
        let mut f = Frame {
            kind: SUGGEST,
            stream: 1,
            ..Default::default()
        };
        f.text = Text::new("异步建议😀".repeat(count));
        out.push((format!("suggest-units-{}", f.text.utf16.len()), f));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_boundaries_and_negotiation() {
        assert_eq!(offsets("a你😀"), [(0, 0), (1, 1), (4, 2), (8, 4)]);
        assert_eq!(negotiate(1, 1, u64::MAX).unwrap(), (1, 0));
        assert_eq!(negotiate(1, 3, u64::MAX).unwrap(), (2, KNOWN_CAPS));
        assert!(negotiate(3, 4, 0).is_err());
        let mut f = Frame {
            text: Text::new("😀"),
            cursor: 1,
            ..Default::default()
        };
        assert!(f.validate().is_err());
        f.cursor = 2;
        f.validate().unwrap();
    }
}
