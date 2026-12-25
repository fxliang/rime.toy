use crate::{Result, model::*, pb2, wire_v2_capnp as cp};
use prost::Message;

#[derive(Clone, Copy, Debug)]
pub enum Codec {
    Prost,
    Capnp,
}
impl Codec {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "prost" => Ok(Self::Prost),
            "capnp" => Ok(Self::Capnp),
            _ => Err(format!("unknown codec: {s}").into()),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Prost => "prost",
            Self::Capnp => "capnp",
        }
    }
    pub fn modes(self) -> &'static [TextMode] {
        match self {
            Self::Prost => &[TextMode::Utf8, TextMode::Utf16Bytes, TextMode::Utf16Units],
            Self::Capnp => &[TextMode::Utf8, TextMode::Utf16Units],
        }
    }
}

fn bytes(t: &Text) -> Vec<u8> {
    t.utf16.iter().flat_map(|u| u.to_le_bytes()).collect()
}
fn units(t: &Text) -> Vec<u32> {
    t.utf16.iter().map(|&u| u as u32).collect()
}
fn pb_candidate(c: &Candidate, mode: TextMode) -> pb2::Candidate {
    match mode {
        TextMode::Utf8 => pb2::Candidate {
            label: c.label.utf8.clone(),
            text: c.text.utf8.clone(),
            comment: c.comment.utf8.clone(),
            ..Default::default()
        },
        TextMode::Utf16Bytes => pb2::Candidate {
            label16: bytes(&c.label),
            text16: bytes(&c.text),
            comment16: bytes(&c.comment),
            ..Default::default()
        },
        TextMode::Utf16Units => pb2::Candidate {
            label_units: units(&c.label),
            text_units: units(&c.text),
            comment_units: units(&c.comment),
            ..Default::default()
        },
    }
}
pub fn protobuf(f: &Frame, mode: TextMode) -> pb2::Frame {
    let mut p = pb2::Frame {
        version: f.version,
        kind: f.kind,
        session: f.session,
        seq: f.seq,
        cancel: f.cancel,
        applied: f.applied,
        revision: f.revision,
        stream: f.stream,
        key: f.key,
        modifiers: f.modifiers,
        handled: f.handled,
        cursor: f.cursor,
        candidates: f.candidates.iter().map(|c| pb_candidate(c, mode)).collect(),
        text_encoding: mode.code(),
        capabilities: f.capabilities,
        chunk_offset: f.chunk_offset,
        final_chunk: f.final_chunk,
        ..Default::default()
    };
    match mode {
        TextMode::Utf8 => {
            p.text = f.text.utf8.clone();
            p.commit = f.commit.utf8.clone();
        }
        TextMode::Utf16Bytes => {
            p.text16 = bytes(&f.text);
            p.commit16 = bytes(&f.commit);
        }
        TextMode::Utf16Units => {
            p.text_units = units(&f.text);
            p.commit_units = units(&f.commit);
        }
    }
    p
}
fn set_units(mut list: capnp::primitive_list::Builder<'_, u16>, t: &Text) {
    for (i, &u) in t.utf16.iter().enumerate() {
        list.set(i as u32, u);
    }
}
pub fn cap_message(
    f: &Frame,
    mode: TextMode,
) -> Result<capnp::message::Builder<capnp::message::HeapAllocator>> {
    if mode == TextMode::Utf16Bytes {
        return Err("capnp uses List(UInt16), not UTF-16 bytes".into());
    }
    let mut m = capnp::message::Builder::new_default();
    {
        let mut p = m.init_root::<cp::frame::Builder<'_>>();
        p.set_version(f.version);
        p.set_kind(f.kind);
        p.set_session(f.session);
        p.set_seq(f.seq);
        p.set_cancel(f.cancel);
        p.set_applied(f.applied);
        p.set_revision(f.revision);
        p.set_stream(f.stream);
        p.set_key(f.key);
        p.set_modifiers(f.modifiers);
        p.set_handled(f.handled);
        p.set_cursor(f.cursor);
        p.set_text_encoding(mode.code());
        p.set_capabilities(f.capabilities);
        p.set_chunk_offset(f.chunk_offset);
        p.set_final_chunk(f.final_chunk);
        match mode {
            TextMode::Utf8 => {
                p.set_text(f.text.utf8.as_str());
                p.set_commit(f.commit.utf8.as_str());
            }
            _ => {
                set_units(p.reborrow().init_text16(f.text.utf16.len() as u32), &f.text);
                set_units(
                    p.reborrow().init_commit16(f.commit.utf16.len() as u32),
                    &f.commit,
                );
            }
        }
        let mut candidates = p.reborrow().init_candidates(f.candidates.len() as u32);
        for (i, c) in f.candidates.iter().enumerate() {
            let mut p = candidates.reborrow().get(i as u32);
            match mode {
                TextMode::Utf8 => {
                    p.set_label(c.label.utf8.as_str());
                    p.set_text(c.text.utf8.as_str());
                    p.set_comment(c.comment.utf8.as_str());
                }
                _ => {
                    set_units(
                        p.reborrow().init_label16(c.label.utf16.len() as u32),
                        &c.label,
                    );
                    set_units(p.reborrow().init_text16(c.text.utf16.len() as u32), &c.text);
                    set_units(
                        p.reborrow().init_comment16(c.comment.utf16.len() as u32),
                        &c.comment,
                    );
                }
            }
        }
    }
    Ok(m)
}

pub fn options() -> capnp::message::ReaderOptions {
    capnp::message::ReaderOptions {
        traversal_limit_in_words: Some(MAX_FRAME / 8 * 4),
        nesting_limit: 16,
    }
}
pub fn encode(codec: Codec, mode: TextMode, f: &Frame) -> Result<Vec<u8>> {
    let out = match codec {
        Codec::Prost => protobuf(f, mode).encode_to_vec(),
        Codec::Capnp => capnp::serialize::write_message_to_words(&cap_message(f, mode)?),
    };
    if out.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    Ok(out)
}

fn from_units(v: Vec<u16>) -> Result<Text> {
    Ok(Text {
        utf8: String::from_utf16(&v)?,
        utf16: v,
    })
}
fn decode_text(mode: u32, s: String, b: Vec<u8>, u: Vec<u32>) -> Result<Text> {
    match mode {
        0 => Ok(Text::new(s)),
        1 => {
            if b.len() % 2 != 0 {
                return Err("odd UTF-16 byte length".into());
            }
            from_units(
                b.chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect(),
            )
        }
        2 => from_units(
            u.into_iter()
                .map(u16::try_from)
                .collect::<std::result::Result<_, _>>()?,
        ),
        _ => Err("unknown text encoding".into()),
    }
}
pub fn decode(codec: Codec, data: &[u8]) -> Result<Frame> {
    if data.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    let f = match codec {
        Codec::Prost => {
            let p = pb2::Frame::decode(data)?;
            Frame {
                version: p.version,
                kind: p.kind,
                session: p.session,
                seq: p.seq,
                cancel: p.cancel,
                applied: p.applied,
                revision: p.revision,
                stream: p.stream,
                key: p.key,
                modifiers: p.modifiers,
                handled: p.handled,
                cursor: p.cursor,
                capabilities: p.capabilities,
                chunk_offset: p.chunk_offset,
                final_chunk: p.final_chunk,
                text: decode_text(p.text_encoding, p.text, p.text16, p.text_units)?,
                commit: decode_text(p.text_encoding, p.commit, p.commit16, p.commit_units)?,
                candidates: p
                    .candidates
                    .into_iter()
                    .map(|c| {
                        Ok(Candidate {
                            label: decode_text(p.text_encoding, c.label, c.label16, c.label_units)?,
                            text: decode_text(p.text_encoding, c.text, c.text16, c.text_units)?,
                            comment: decode_text(
                                p.text_encoding,
                                c.comment,
                                c.comment16,
                                c.comment_units,
                            )?,
                        })
                    })
                    .collect::<Result<_>>()?,
            }
        }
        Codec::Capnp => {
            let m = capnp::serialize::read_message(std::io::Cursor::new(data), options())?;
            let p = m.get_root::<cp::frame::Reader<'_>>()?;
            let read = |s: capnp::Result<capnp::text::Reader<'_>>,
                        u: capnp::Result<capnp::primitive_list::Reader<'_, u16>>|
             -> Result<Text> {
                match p.get_text_encoding() {
                    0 => Ok(Text::new(s?.to_str()?)),
                    2 => from_units(u?.iter().collect()),
                    _ => Err("unknown capnp text encoding".into()),
                }
            };
            Frame {
                version: p.get_version(),
                kind: p.get_kind(),
                session: p.get_session(),
                seq: p.get_seq(),
                cancel: p.get_cancel(),
                applied: p.get_applied(),
                revision: p.get_revision(),
                stream: p.get_stream(),
                key: p.get_key(),
                modifiers: p.get_modifiers(),
                handled: p.get_handled(),
                cursor: p.get_cursor(),
                capabilities: p.get_capabilities(),
                chunk_offset: p.get_chunk_offset(),
                final_chunk: p.get_final_chunk(),
                text: read(p.get_text(), p.get_text16())?,
                commit: read(p.get_commit(), p.get_commit16())?,
                candidates: p
                    .get_candidates()?
                    .iter()
                    .map(|c| {
                        Ok(Candidate {
                            label: read(c.get_label(), c.get_label16())?,
                            text: read(c.get_text(), c.get_text16())?,
                            comment: read(c.get_comment(), c.get_comment16())?,
                        })
                    })
                    .collect::<Result<_>>()?,
            }
        }
    };
    f.validate()?;
    Ok(f)
}

pub(crate) fn fold_units(units: &[u16], cursor: Option<u32>) -> Result<u64> {
    if let Some(cursor) = cursor {
        let p = cursor as usize;
        if p > units.len()
            || (p > 0
                && p < units.len()
                && (0xd800..=0xdbff).contains(&units[p - 1])
                && (0xdc00..=0xdfff).contains(&units[p]))
        {
            return Err("invalid UTF-16 cursor".into());
        }
    }
    let mut hash = 0u64;
    for c in char::decode_utf16(units.iter().copied()) {
        hash = hash.wrapping_mul(31).wrapping_add(c? as u64);
    }
    Ok(hash)
}
fn visit_pb(mode: u32, s: &str, bytes: &[u8], units: &[u32], cursor: Option<u32>) -> Result<u64> {
    match mode {
        // Model conversion to the contiguous UTF-16 required by Windows APIs.
        0 => fold_units(&s.encode_utf16().collect::<Vec<_>>(), cursor),
        1 => {
            if bytes.len() % 2 != 0 {
                return Err("odd UTF-16 byte length".into());
            }
            fold_units(
                &bytes
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect::<Vec<_>>(),
                cursor,
            )
        }
        2 => fold_units(
            &units
                .iter()
                .map(|&u| u16::try_from(u))
                .collect::<std::result::Result<Vec<_>, _>>()?,
            cursor,
        ),
        _ => Err("unknown text encoding".into()),
    }
}
/// Fully consume text, not just retrieve the root. Capnp's reader owns aligned
/// receive words here; its stream-parser copy is deliberately included.
pub fn visit(codec: Codec, data: &[u8]) -> Result<u64> {
    if data.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    match codec {
        Codec::Prost => {
            let p = pb2::Frame::decode(data)?;
            visit_pb_frame(&p)
        }
        Codec::Capnp => {
            let m = capnp::serialize::read_message(std::io::Cursor::new(data), options())?;
            let p = m.get_root::<cp::frame::Reader<'_>>()?;
            visit_cap_reader(p)
        }
    }
}

fn visit_pb_frame(p: &pb2::Frame) -> Result<u64> {
    let mut sum = p.seq ^ p.session ^ p.revision ^ p.kind as u64;
    sum ^= visit_pb(
        p.text_encoding,
        &p.text,
        &p.text16,
        &p.text_units,
        Some(p.cursor),
    )?;
    sum ^= visit_pb(
        p.text_encoding,
        &p.commit,
        &p.commit16,
        &p.commit_units,
        None,
    )?;
    for c in &p.candidates {
        sum ^= visit_pb(p.text_encoding, &c.label, &c.label16, &c.label_units, None)?;
        sum ^= visit_pb(p.text_encoding, &c.text, &c.text16, &c.text_units, None)?;
        sum ^= visit_pb(
            p.text_encoding,
            &c.comment,
            &c.comment16,
            &c.comment_units,
            None,
        )?;
    }
    if p.session == 0 || !(1..=6).contains(&p.kind) || p.candidates.len() > 1024 {
        return Err("invalid frame".into());
    }
    Ok(sum)
}

pub fn consume_owned(f: &Frame) -> Result<u64> {
    let mut sum = f.seq ^ f.session ^ f.revision ^ f.kind as u64;
    sum ^= fold_units(&f.text.utf16, Some(f.cursor))?;
    sum ^= fold_units(&f.commit.utf16, None)?;
    for c in &f.candidates {
        for t in [&c.label, &c.text, &c.comment] {
            sum ^= fold_units(&t.utf16, None)?;
        }
    }
    Ok(sum)
}

/// Fully consume an aligned frame and retain only routing scalars for the pipe
/// harness. No text reference escapes the lifetime of the receive buffer.
pub fn inspect_aligned(codec: Codec, words: &[capnp::Word], len: usize) -> Result<Frame> {
    let mut data = capnp::Word::words_to_bytes(words)
        .get(..len)
        .ok_or("invalid receive length")?;
    if len > MAX_FRAME {
        return Err("frame too large".into());
    }
    match codec {
        Codec::Prost => {
            let p = pb2::Frame::decode(data)?;
            std::hint::black_box(visit_pb_frame(&p)?);
            Ok(Frame {
                version: p.version,
                kind: p.kind,
                session: p.session,
                seq: p.seq,
                revision: p.revision,
                stream: p.stream,
                ..Default::default()
            })
        }
        Codec::Capnp => {
            let m = capnp::serialize::read_message_from_flat_slice(&mut data, options())?;
            if !data.is_empty() {
                return Err("trailing capnp data".into());
            }
            let p = m.get_root::<cp::frame::Reader<'_>>()?;
            std::hint::black_box(visit_cap_reader(p)?);
            Ok(Frame {
                version: p.get_version(),
                kind: p.get_kind(),
                session: p.get_session(),
                seq: p.get_seq(),
                revision: p.get_revision(),
                stream: p.get_stream(),
                ..Default::default()
            })
        }
    }
}

fn visit_cap_reader(p: cp::frame::Reader<'_>) -> Result<u64> {
    let read = |s: capnp::Result<capnp::text::Reader<'_>>,
                u: capnp::Result<capnp::primitive_list::Reader<'_, u16>>,
                cursor: Option<u32>|
     -> Result<u64> {
        match p.get_text_encoding() {
            0 => fold_units(&s?.to_str()?.encode_utf16().collect::<Vec<_>>(), cursor),
            2 => {
                let list = u?;
                match list.as_slice() {
                    Some(slice) => fold_units(slice, cursor),
                    None => fold_units(&list.iter().collect::<Vec<_>>(), cursor),
                }
            }
            _ => Err("unknown text encoding".into()),
        }
    };
    let mut sum = p.get_seq() ^ p.get_session() ^ p.get_revision() ^ p.get_kind() as u64;
    sum ^= read(p.get_text(), p.get_text16(), Some(p.get_cursor()))?;
    sum ^= read(p.get_commit(), p.get_commit16(), None)?;
    let candidates = p.get_candidates()?;
    if p.get_session() == 0 || !(1..=6).contains(&p.get_kind()) || candidates.len() > 1024 {
        return Err("invalid frame".into());
    }
    for c in candidates {
        sum ^= read(c.get_label(), c.get_label16(), None)?;
        sum ^= read(c.get_text(), c.get_text16(), None)?;
        sum ^= read(c.get_comment(), c.get_comment16(), None)?;
    }
    Ok(sum)
}

/// The caller owns aligned receive words. This excludes the copy from a byte
/// receive buffer and models receiving directly into an aligned pool.
pub fn visit_aligned(codec: Codec, words: &[capnp::Word]) -> Result<u64> {
    let mut data = capnp::Word::words_to_bytes(words);
    if matches!(codec, Codec::Prost) {
        return visit(codec, data);
    }
    if data.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    let m = capnp::serialize::read_message_from_flat_slice(&mut data, options())?;
    if !data.is_empty() {
        return Err("trailing capnp data".into());
    }
    visit_cap_reader(m.get_root::<cp::frame::Reader<'_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pb1, wire_v1_capnp};
    #[test]
    fn all_samples_roundtrip_and_consume_identically() {
        for (_, f) in samples() {
            let baseline = visit(
                Codec::Prost,
                &encode(Codec::Prost, TextMode::Utf8, &f).unwrap(),
            )
            .unwrap();
            for codec in [Codec::Prost, Codec::Capnp] {
                for &mode in codec.modes() {
                    let bytes = encode(codec, mode, &f).unwrap();
                    assert_eq!(decode(codec, &bytes).unwrap(), f);
                    assert_eq!(consume_owned(&f).unwrap(), baseline);
                    assert_eq!(visit(codec, &bytes).unwrap(), baseline);
                    let mut aligned = capnp::Word::allocate_zeroed_vec(bytes.len().div_ceil(8));
                    capnp::Word::words_to_bytes_mut(&mut aligned)[..bytes.len()]
                        .copy_from_slice(&bytes);
                    let header = inspect_aligned(codec, &aligned, bytes.len()).unwrap();
                    assert_eq!(
                        (header.kind, header.session, header.seq, header.revision),
                        (f.kind, f.session, f.seq, f.revision)
                    );
                    if matches!(codec, Codec::Capnp) {
                        assert_eq!(visit_aligned(codec, &aligned).unwrap(), baseline);
                    }
                }
            }
        }
    }
    #[test]
    fn independent_v1_v2_schema_compatibility() {
        let f = Frame {
            text: Text::new("旧客户端😀"),
            capabilities: KNOWN_CAPS,
            candidates: vec![Candidate {
                label: Text::new("1"),
                text: Text::new("候选😀"),
                comment: Text::new("注"),
            }],
            ..Default::default()
        };
        let old = pb1::Frame::decode(encode(Codec::Prost, TextMode::Utf8, &f).unwrap().as_slice())
            .unwrap();
        assert_eq!(old.text, f.text.utf8);
        assert_eq!(old.candidates[0].text, f.candidates[0].text.utf8);
        let upgraded = pb2::Frame::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(upgraded.capabilities, 0); // prost drops unknown fields when re-encoding.
        assert_eq!(upgraded.text, f.text.utf8);
        let old = pb1::Frame {
            session: 1,
            kind: KEY,
            text: "v1".into(),
            ..Default::default()
        };
        let newer = pb2::Frame::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(newer.text_encoding, 0);
        assert_eq!(newer.capabilities, 0);

        let raw = encode(Codec::Capnp, TextMode::Utf8, &f).unwrap();
        let m = capnp::serialize::read_message(std::io::Cursor::new(&raw), options()).unwrap();
        let old = m.get_root::<wire_v1_capnp::frame::Reader<'_>>().unwrap();
        assert_eq!(old.get_text().unwrap().to_str().unwrap(), f.text.utf8);
        assert_eq!(
            old.get_candidates()
                .unwrap()
                .get(0)
                .get_text()
                .unwrap()
                .to_str()
                .unwrap(),
            f.candidates[0].text.utf8
        );
        let mut forwarded = capnp::message::Builder::new_default();
        forwarded.set_root(old).unwrap();
        let newer = forwarded
            .get_root_as_reader::<cp::frame::Reader<'_>>()
            .unwrap();
        assert_eq!(newer.get_capabilities(), KNOWN_CAPS); // Struct copy retains unknown slots.
        let raw = encode(Codec::Capnp, TextMode::Utf16Units, &f).unwrap();
        let m = capnp::serialize::read_message(std::io::Cursor::new(raw), options()).unwrap();
        let old = m.get_root::<wire_v1_capnp::frame::Reader<'_>>().unwrap();
        let mut forwarded = capnp::message::Builder::new_default();
        forwarded.set_root(old).unwrap();
        let newer = forwarded
            .get_root_as_reader::<cp::frame::Reader<'_>>()
            .unwrap();
        assert_eq!(
            newer.get_text16().unwrap().iter().collect::<Vec<_>>(),
            f.text.utf16
        );
        assert_eq!(
            newer
                .get_candidates()
                .unwrap()
                .get(0)
                .get_text16()
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            f.candidates[0].text.utf16
        );
        let mut old_writer = capnp::message::Builder::new_default();
        let mut old = old_writer.init_root::<wire_v1_capnp::frame::Builder<'_>>();
        old.set_session(1);
        old.set_kind(KEY);
        old.set_text("v1");
        let raw = capnp::serialize::write_message_to_words(&old_writer);
        let m = capnp::serialize::read_message(std::io::Cursor::new(raw), options()).unwrap();
        let newer = m.get_root::<cp::frame::Reader<'_>>().unwrap();
        assert_eq!(newer.get_text_encoding(), 0);
        assert_eq!(newer.get_capabilities(), 0);
        assert_eq!(newer.get_text().unwrap().to_str().unwrap(), "v1");
    }
    #[test]
    fn text_upgrade_requires_capability_and_downgrades_for_v1() {
        let f = Frame {
            text: Text::new("兼容😀"),
            ..Default::default()
        };
        for codec in [Codec::Prost, Codec::Capnp] {
            let (v, caps) = negotiate(1, 1, KNOWN_CAPS).unwrap();
            let mode = negotiated_text(TextMode::Utf16Units, v, caps);
            assert_eq!(mode, TextMode::Utf8);
            let raw = encode(codec, mode, &f).unwrap();
            match codec {
                Codec::Prost => assert_eq!(
                    pb1::Frame::decode(raw.as_slice()).unwrap().text,
                    f.text.utf8
                ),
                Codec::Capnp => {
                    let m = capnp::serialize::read_message(std::io::Cursor::new(raw), options())
                        .unwrap();
                    assert_eq!(
                        m.get_root::<wire_v1_capnp::frame::Reader<'_>>()
                            .unwrap()
                            .get_text()
                            .unwrap()
                            .to_str()
                            .unwrap(),
                        f.text.utf8
                    );
                }
            }
            assert_eq!(
                negotiated_text(TextMode::Utf16Units, 2, KNOWN_CAPS),
                TextMode::Utf16Units
            );
        }
    }
    #[test]
    fn rejects_unknown_operations_encodings_and_malformed_text() {
        for codec in [Codec::Prost, Codec::Capnp] {
            let f = Frame {
                kind: 999,
                ..Default::default()
            };
            assert!(decode(codec, &encode(codec, TextMode::Utf8, &f).unwrap()).is_err());
            let raw = encode(codec, TextMode::Utf8, &Frame::default()).unwrap();
            assert!(decode(codec, &[]).is_err());
            // A protobuf prefix ending on a field boundary can be a valid message.
            // Exercise all prefixes for parser robustness without assuming rejection.
            for length in 0..raw.len() {
                let _ = decode(codec, &raw[..length]);
            }
        }
        let mut f = protobuf(&Frame::default(), TextMode::Utf16Bytes);
        f.text16 = vec![0];
        assert!(decode(Codec::Prost, &f.encode_to_vec()).is_err());
        f.text16 = vec![0, 0xd8];
        assert!(decode(Codec::Prost, &f.encode_to_vec()).is_err());
        f.text_encoding = 2;
        f.text_units = vec![0x10000];
        assert!(decode(Codec::Prost, &f.encode_to_vec()).is_err());
        let f = Frame {
            text: Text {
                utf8: String::new(),
                utf16: vec![0xd800],
            },
            ..Default::default()
        };
        assert!(
            decode(
                Codec::Capnp,
                &encode(Codec::Capnp, TextMode::Utf16Units, &f).unwrap()
            )
            .is_err()
        );
    }
}
