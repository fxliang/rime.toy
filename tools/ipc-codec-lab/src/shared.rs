//! Protobuf with Bytes-backed fields and a recyclable receive buffer.
//! Text is consumed before recycling; a retained Bytes slice must prevent reuse.
use crate::{Result, codec::fold_units, model::*, pb_shared};
use bytes::{Bytes, BytesMut};
use prost::Message;
use std::io::Read;

#[derive(Default)]
pub struct Scratch {
    units: Vec<u16>,
}
impl Scratch {
    fn text(
        &mut self,
        mode: u32,
        utf8: &str,
        le: &[u8],
        units: &[u32],
        cursor: Option<u32>,
    ) -> Result<u64> {
        self.units.clear();
        match mode {
            0 => self.units.extend(utf8.encode_utf16()),
            1 => {
                if le.len() % 2 != 0 {
                    return Err("odd UTF-16 byte length".into());
                }
                self.units.reserve(le.len() / 2);
                self.units
                    .extend(le.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])));
            }
            2 => {
                self.units.reserve(units.len());
                for &unit in units {
                    self.units.push(u16::try_from(unit)?);
                }
            }
            _ => return Err("unknown text encoding".into()),
        }
        fold_units(&self.units, cursor)
    }
}

/// Returns only the routing fields. No borrowed text escapes this call.
pub fn consume(data: Bytes, scratch: &mut Scratch) -> Result<(u64, Frame)> {
    if data.len() > MAX_FRAME {
        return Err("frame too large".into());
    }
    let p = pb_shared::Frame::decode(data)?;
    if p.session == 0 || !(1..=6).contains(&p.kind) || p.candidates.len() > 1024 {
        return Err("invalid frame".into());
    }
    let mut hash = p.seq ^ p.session ^ p.revision ^ p.kind as u64;
    hash ^= scratch.text(
        p.text_encoding,
        &p.text,
        &p.text16,
        &p.text_units,
        Some(p.cursor),
    )?;
    hash ^= scratch.text(
        p.text_encoding,
        &p.commit,
        &p.commit16,
        &p.commit_units,
        None,
    )?;
    for c in &p.candidates {
        hash ^= scratch.text(p.text_encoding, &c.label, &c.label16, &c.label_units, None)?;
        hash ^= scratch.text(p.text_encoding, &c.text, &c.text16, &c.text_units, None)?;
        hash ^= scratch.text(
            p.text_encoding,
            &c.comment,
            &c.comment16,
            &c.comment_units,
            None,
        )?;
    }
    Ok((
        hash,
        Frame {
            version: p.version,
            kind: p.kind,
            session: p.session,
            seq: p.seq,
            revision: p.revision,
            stream: p.stream,
            ..Default::default()
        },
    ))
}

#[derive(Default)]
pub struct ReceiveBuffer {
    buffer: BytesMut,
}
impl ReceiveBuffer {
    pub fn read(&mut self, reader: &mut impl Read) -> Result<Bytes> {
        let mut header = [0; 4];
        reader.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header) as usize;
        if len == 0 || len > MAX_FRAME {
            return Err("invalid incoming length".into());
        }
        self.buffer.resize(len, 0);
        reader.read_exact(&mut self.buffer)?;
        Ok(std::mem::take(&mut self.buffer).freeze())
    }
    /// False means another owner retained a frame/slice. Never overwrite it.
    pub fn recycle(&mut self, bytes: Bytes) -> bool {
        match bytes.try_into_mut() {
            Ok(mut buffer) => {
                buffer.clear();
                self.buffer = buffer;
                true
            }
            Err(_) => false,
        }
    }
    pub fn consume(&mut self, reader: &mut impl Read, scratch: &mut Scratch) -> Result<Frame> {
        let data = self.read(reader)?;
        let result = consume(data.clone(), scratch);
        if !self.recycle(data) {
            return Err("unexpected retained receive buffer".into());
        }
        let (hash, frame) = result?;
        std::hint::black_box(hash);
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codec::{self, Codec},
        pb2,
    };
    use std::io::Cursor;

    fn framed(raw: &[u8]) -> Vec<u8> {
        let mut out = (raw.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(raw);
        out
    }
    #[test]
    fn bytes_fields_preserve_wire_and_all_sample_results() {
        let mut scratch = Scratch::default();
        let mut pool = ReceiveBuffer::default();
        for (_, frame) in samples() {
            for &mode in Codec::Prost.modes() {
                let raw = codec::encode(Codec::Prost, mode, &frame).unwrap();
                let shared = pb_shared::Frame::decode(Bytes::copy_from_slice(&raw)).unwrap();
                assert_eq!(shared.encode_to_vec(), raw);
                assert_eq!(
                    pb2::Frame::decode(shared.encode_to_vec().as_slice()).unwrap(),
                    codec::protobuf(&frame, mode)
                );
                assert_eq!(
                    consume(Bytes::copy_from_slice(&raw), &mut scratch)
                        .unwrap()
                        .0,
                    codec::visit(Codec::Prost, &raw).unwrap()
                );
                let got = pool
                    .consume(&mut Cursor::new(framed(&raw)), &mut scratch)
                    .unwrap();
                assert_eq!(
                    (got.kind, got.seq, got.session),
                    (frame.kind, frame.seq, frame.session)
                );
            }
        }
    }
    #[test]
    fn fields_share_receive_storage_and_retained_data_prevents_reuse() {
        let frame = Frame {
            text: Text::new("测试😀"),
            ..Default::default()
        };
        let raw = codec::encode(Codec::Prost, TextMode::Utf16Bytes, &frame).unwrap();
        let mut pool = ReceiveBuffer::default();
        let data = pool.read(&mut Cursor::new(framed(&raw))).unwrap();
        let p = pb_shared::Frame::decode(data.clone()).unwrap();
        let start = data.as_ptr() as usize;
        let pointer = p.text16.as_ptr() as usize;
        assert!(pointer >= start && pointer + p.text16.len() <= start + data.len());
        let preserved = p.text16.clone();
        let expected = preserved.to_vec();
        assert!(!pool.recycle(data));
        let mut scratch = Scratch::default();
        let changed = Frame {
            text: Text::new("新的文本"),
            ..Default::default()
        };
        let changed = codec::encode(Codec::Prost, TextMode::Utf16Bytes, &changed).unwrap();
        pool.consume(&mut Cursor::new(framed(&changed)), &mut scratch)
            .unwrap();
        assert_eq!(preserved.as_ref(), expected.as_slice());
        drop(p);
        let data = pool.read(&mut Cursor::new(framed(&raw))).unwrap();
        let pointer = data.as_ptr();
        assert!(pool.recycle(data));
        let reused = pool.read(&mut Cursor::new(framed(&raw))).unwrap();
        assert_eq!(pointer, reused.as_ptr());
    }
    #[test]
    fn rejects_malformed_text_and_recovers_after_decode_failure() {
        let mut p = pb_shared::Frame {
            session: 1,
            kind: KEY,
            text_encoding: 1,
            ..Default::default()
        };
        let mut scratch = Scratch::default();
        let mut pool = ReceiveBuffer::default();
        assert!(
            pool.consume(&mut Cursor::new([2, 0, 0, 0, 1]), &mut scratch)
                .is_err()
        );
        for invalid in [vec![0], vec![0, 0xd8]] {
            p.text16 = Bytes::from(invalid);
            assert!(
                pool.consume(&mut Cursor::new(framed(&p.encode_to_vec())), &mut scratch)
                    .is_err()
            );
        }
        p.text16 = Bytes::from_static(&[0x3d, 0xd8, 0, 0xde]);
        p.cursor = 1;
        assert!(consume(Bytes::from(p.encode_to_vec()), &mut scratch).is_err());
        p.cursor = 2;
        assert!(
            pool.consume(&mut Cursor::new(framed(&p.encode_to_vec())), &mut scratch)
                .is_ok()
        );
        p.text_encoding = 999;
        assert!(consume(Bytes::from(p.encode_to_vec()), &mut scratch).is_err());
        for length in [0, MAX_FRAME as u32 + 1] {
            assert!(pool.read(&mut Cursor::new(length.to_le_bytes())).is_err());
        }
    }
}
