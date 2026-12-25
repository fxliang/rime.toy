//! Pinned fork wire schema versus experimental text policy. No fork runtime,
//! TSF, transport, domain adapter, or scheduling performance is measured here.
use crate::{Result, bench::measure, fork_pb as old, fork_policy_pb as new};
use bytes::Bytes;
use prost::Message;
use serde::Serialize;
use std::hint::black_box;

#[derive(Serialize)]
pub struct Row {
    sample: String,
    strategy: String,
    operation: String,
    consumers: usize,
    iterations: usize,
    body_bytes: usize,
    ns_per_op: f64,
    allocations_per_op: f64,
    allocated_bytes_per_op: f64,
}

fn samples() -> Vec<(&'static str, old::ServerFrame)> {
    [
        ("key-state", "", "", 0),
        ("ascii-preedit", "zhongwen", "", 0),
        ("han-preedit", "中文输入测试𠀀", "", 0),
        ("ten-candidates", "中文输入测试𠀀", "", 10),
        ("large-han-commit", "", "中文输入𠀀", 0),
    ]
    .into_iter()
    .map(|(name, preedit, commit, candidates)| {
        let update = old::Update {
            seq: 300,
            cancel_seq: 100,
            handled: true,
            commit: commit.repeat(1024),
            composition: (!preedit.is_empty()).then(|| old::Composition {
                preedit: preedit.into(),
                cursor_utf16: preedit.encode_utf16().count() as u32,
                raw_input: "zhongwen".into(),
                candidates_seq: 299,
                renderer_preedit: None,
            }),
            candidate_page: (candidates > 0).then(|| old::CandidatePage {
                candidates: (0..candidates).map(|i| format!("中文候选𠀀{i}")).collect(),
                selected: 2,
            }),
            ..Default::default()
        };
        (
            name,
            old::ServerFrame {
                body: Some(old::server_frame::Body::Update(update)),
            },
        )
    })
    .collect()
}

fn utf16_bytes(text: &str) -> Bytes {
    // One initial reservation per new revision avoids iterator growth. Vec-to-
    // Bytes may shrink spare capacity; that cost is also measured. Cached
    // revisions reuse Bytes. The reserved capacity is counted in allocated bytes.
    let mut output = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        output.extend_from_slice(&unit.to_le_bytes());
    }
    output.into()
}

fn policy(frame: &old::ServerFrame, utf16: bool) -> new::ServerFrame {
    // Copy identical UTF-8 fields via the wire, outside the measured cold text
    // conversion. Production domain-object construction is intentionally excluded.
    let mut frame = new::ServerFrame::decode(frame.encode_to_vec().as_slice()).unwrap();
    if utf16 {
        let Some(new::server_frame::Body::Update(u)) = &mut frame.body else {
            unreachable!()
        };
        u.text_encoding = 1;
        u.commit_utf16_le = utf16_bytes(&u.commit);
        u.commit.clear();
        if let Some(c) = &mut u.composition {
            c.preedit_utf16_le = utf16_bytes(&c.preedit);
            c.preedit.clear();
        }
    }
    frame
}

fn consume_text(text: &str, scratch: &mut Vec<u16>, fresh: bool) -> usize {
    if fresh {
        return black_box(text.encode_utf16().collect::<Vec<_>>()).len();
    }
    scratch.clear();
    scratch.extend(text.encode_utf16());
    black_box(&*scratch).len()
}

fn consume_bytes(text: &[u8], scratch: &mut Vec<u16>) -> Result<usize> {
    if text.len() % 2 != 0 {
        return Err("odd UTF-16".into());
    }
    scratch.clear();
    scratch.extend(
        text.chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]])),
    );
    // Validate and touch every code unit. A native Windows consumer still needs
    // contiguous aligned u16 storage; bytes are never cast to &[u16].
    for c in char::decode_utf16(scratch.iter().copied()) {
        black_box(c?);
    }
    Ok(black_box(&*scratch).len())
}

fn consume_old(raw: &[u8], scratch: &mut Vec<u16>, fresh: bool) -> Result<usize> {
    let frame = old::ServerFrame::decode(raw)?;
    let Some(old::server_frame::Body::Update(u)) = frame.body else {
        return Err("update expected".into());
    };
    let mut units = consume_text(&u.commit, scratch, fresh);
    if let Some(c) = u.composition {
        units += consume_text(&c.preedit, scratch, fresh);
    }
    if let Some(p) = u.candidate_page {
        for c in p.candidates {
            units += consume_text(&c, scratch, fresh);
        }
    }
    Ok(units)
}

fn consume_new(raw: Bytes, scratch: &mut Vec<u16>) -> Result<usize> {
    let frame = new::ServerFrame::decode(raw)?;
    let Some(new::server_frame::Body::Update(u)) = frame.body else {
        return Err("update expected".into());
    };
    let mut units = if u.text_encoding == 1 {
        consume_bytes(&u.commit_utf16_le, scratch)?
    } else {
        consume_text(&u.commit, scratch, false)
    };
    if let Some(c) = u.composition {
        units += if u.text_encoding == 1 {
            consume_bytes(&c.preedit_utf16_le, scratch)?
        } else {
            consume_text(&c.preedit, scratch, false)
        };
    }
    if let Some(p) = u.candidate_page {
        for c in p.candidates {
            units += consume_text(&c, scratch, false);
        }
    }
    Ok(units)
}

pub fn micro(iterations: usize) -> Result<Vec<Row>> {
    if iterations == 0 {
        return Err("iterations must be nonzero".into());
    }
    let mut rows = Vec::new();
    for (name, original) in samples() {
        let baseline = original.encode_to_vec();
        let Some(old::server_frame::Body::Update(source)) = &original.body else {
            unreachable!()
        };
        for strategy in [
            "fork-fresh",
            "fork-reused-scratch",
            "policy-utf8",
            "policy-utf16",
        ] {
            let utf16 = strategy == "policy-utf16";
            let prepared = policy(&original, utf16);
            let raw = Bytes::from(if strategy.starts_with("fork-") {
                baseline.clone()
            } else {
                prepared.encode_to_vec()
            });
            for consumers in [1, 2] {
                for operation in [
                    "receive-consume",
                    "encode-consume-cached",
                    "encode-consume-cold",
                ] {
                    let mut scratch: Vec<Vec<u16>> = (0..consumers).map(|_| Vec::new()).collect();
                    let mut output = Vec::new();
                    let mut cold = prepared.clone();
                    let (ns, alloc, bytes) = measure(
                        || {
                            // Cached/cold both serialize once per update, and copy a
                            // complete body for each independent receiver. "receive"
                            // excludes sender encoding but includes that receive copy.
                            let wire = if operation == "receive-consume" {
                                raw.as_ref()
                            } else {
                                output.clear();
                                if strategy.starts_with("fork-") {
                                    original.encode(&mut output)?;
                                } else if utf16 && operation == "encode-consume-cold" {
                                    let Some(new::server_frame::Body::Update(u)) = &mut cold.body
                                    else {
                                        unreachable!()
                                    };
                                    u.commit_utf16_le = utf16_bytes(&source.commit);
                                    if let (Some(c), Some(s)) =
                                        (&mut u.composition, &source.composition)
                                    {
                                        c.preedit_utf16_le = utf16_bytes(&s.preedit);
                                    }
                                    cold.encode(&mut output)?;
                                } else {
                                    prepared.encode(&mut output)?;
                                }
                                output.as_slice()
                            };
                            for s in &mut scratch {
                                if strategy.starts_with("fork-") {
                                    let received = wire.to_vec();
                                    black_box(consume_old(&received, s, strategy == "fork-fresh")?);
                                } else {
                                    let received = Bytes::copy_from_slice(wire);
                                    black_box(consume_new(received, s)?);
                                }
                            }
                            Ok(())
                        },
                        iterations,
                    )?;
                    rows.push(Row {
                        sample: name.into(),
                        strategy: strategy.into(),
                        operation: operation.into(),
                        consumers,
                        iterations,
                        body_bytes: raw.len(),
                        ns_per_op: ns,
                        allocations_per_op: alloc,
                        allocated_bytes_per_op: bytes,
                    });
                }
            }
        }
        // Explicit metadata envelope cost; not a proposal to add it to each key.
        let envelope = new::Envelope {
            request_id: 300,
            session_id: 300,
            context_id: 300,
            generation: 300,
            connection_epoch: 300,
            payload: Bytes::copy_from_slice(&baseline),
        };
        let (ns, alloc, bytes) = measure(
            || {
                black_box(envelope.encode_to_vec());
                Ok(())
            },
            iterations,
        )?;
        rows.push(Row {
            sample: name.into(),
            strategy: "extra-envelope".into(),
            operation: "encode-only".into(),
            consumers: 0,
            iterations,
            body_bytes: envelope.encoded_len(),
            ns_per_op: ns,
            allocations_per_op: alloc,
            allocated_bytes_per_op: bytes,
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_text_and_legacy_fallback() {
        for (_, original) in samples() {
            let raw = original.encode_to_vec();
            let expected = consume_old(&raw, &mut Vec::new(), true).unwrap();
            let fallback = policy(&original, false).encode_to_vec();
            assert_eq!(raw, fallback);
            assert_eq!(
                old::ServerFrame::decode(fallback.as_slice()).unwrap(),
                original
            );
            for utf16 in [false, true] {
                let frame = policy(&original, utf16);
                let raw = Bytes::from(frame.encode_to_vec());
                assert_eq!(consume_new(raw, &mut Vec::new()).unwrap(), expected);
                let Some(new::server_frame::Body::Update(u)) = frame.body else {
                    unreachable!()
                };
                let Some(old::server_frame::Body::Update(o)) = &original.body else {
                    unreachable!()
                };
                if utf16 {
                    assert!(u.commit.is_empty());
                    assert_eq!(
                        String::from_utf16(
                            &u.commit_utf16_le
                                .chunks_exact(2)
                                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                                .collect::<Vec<_>>()
                        )
                        .unwrap(),
                        o.commit
                    );
                    if let (Some(c), Some(original)) = (&u.composition, &o.composition) {
                        assert!(c.preedit.is_empty());
                        assert_eq!(
                            String::from_utf16(
                                &c.preedit_utf16_le
                                    .chunks_exact(2)
                                    .map(|v| u16::from_le_bytes([v[0], v[1]]))
                                    .collect::<Vec<_>>()
                            )
                            .unwrap(),
                            original.preedit
                        );
                        assert_eq!(c.raw_input, original.raw_input);
                        assert_eq!(c.cursor_utf16, original.cursor_utf16);
                    }
                }
                assert_eq!(
                    u.candidate_page.as_ref().map(|p| &p.candidates),
                    o.candidate_page.as_ref().map(|p| &p.candidates)
                );
            }
        }
        assert!(consume_bytes(&[0], &mut Vec::new()).is_err());
        assert!(consume_bytes(&[0, 0xd8], &mut Vec::new()).is_err());
    }
}
