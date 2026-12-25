use crate::{
    Result,
    codec::{self, Codec},
    model::*,
};
use prost::Message;
use serde::Serialize;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};

pub struct CountingAllocator;
static COUNT: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNT.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(l.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if COUNT.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(n as u64, Ordering::Relaxed);
        }
        unsafe { System.realloc(p, l, n) }
    }
}

#[derive(Serialize)]
pub struct MicroRow {
    codec: String,
    text_mode: String,
    sample: String,
    operation: String,
    iterations: usize,
    frame_bytes: usize,
    ns_per_op: f64,
    allocations_per_op: f64,
    allocated_bytes_per_op: f64,
}
pub(crate) fn measure(
    mut op: impl FnMut() -> Result<()>,
    iterations: usize,
) -> Result<(f64, f64, f64)> {
    for _ in 0..50 {
        op()?;
    }
    // Time and allocation counts separately: atomic counters distort timing.
    let start = Instant::now();
    for _ in 0..iterations {
        op()?;
    }
    let ns = start.elapsed().as_nanos() as f64 / iterations as f64;
    ALLOCS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    COUNT.store(true, Ordering::Relaxed);
    let result: Result<()> = (|| {
        for _ in 0..iterations.min(100) {
            op()?;
        }
        Ok(())
    })();
    COUNT.store(false, Ordering::Relaxed);
    result?;
    let n = iterations.min(100) as f64;
    Ok((
        ns,
        ALLOCS.load(Ordering::Relaxed) as f64 / n,
        BYTES.load(Ordering::Relaxed) as f64 / n,
    ))
}
pub fn micro(iterations: usize) -> Result<Vec<MicroRow>> {
    if iterations == 0 {
        return Err("iterations must be nonzero".into());
    }
    let mut rows = Vec::new();
    for codec in [Codec::Prost, Codec::Capnp] {
        for &mode in codec.modes() {
            for (name, f) in samples() {
                let raw = codec::encode(codec, mode, &f)?;
                let prebuilt_pb = if matches!(codec, Codec::Prost) {
                    Some(codec::protobuf(&f, mode))
                } else {
                    None
                };
                let prebuilt_cap = if matches!(codec, Codec::Capnp) {
                    Some(codec::cap_message(&f, mode)?)
                } else {
                    None
                };
                let mut output = Vec::with_capacity(raw.len());
                let mut aligned = capnp::Word::allocate_zeroed_vec(raw.len().div_ceil(8));
                capnp::Word::words_to_bytes_mut(&mut aligned)[..raw.len()].copy_from_slice(&raw);
                for operation in [
                    "prepare-utf16",
                    "encode-cached",
                    "encode-prebuilt",
                    "encode-prebuilt-reused-output",
                    "decode-consume",
                    "decode-consume-aligned",
                    "decode-owned",
                    "end-to-end-cached",
                    "end-to-end-prepare",
                ] {
                    if operation == "decode-consume-aligned" && matches!(codec, Codec::Prost) {
                        continue;
                    }
                    let measured = measure(
                        || {
                            match operation {
                                "prepare-utf16" => {
                                    black_box(f.text.utf8.encode_utf16().collect::<Vec<_>>());
                                    black_box(f.commit.utf8.encode_utf16().collect::<Vec<_>>());
                                    for c in &f.candidates {
                                        for t in [&c.label, &c.text, &c.comment] {
                                            black_box(t.utf8.encode_utf16().collect::<Vec<_>>());
                                        }
                                    }
                                }
                                "encode-cached" => {
                                    black_box(codec::encode(codec, mode, black_box(&f))?);
                                }
                                "encode-prebuilt" => match (&prebuilt_pb, &prebuilt_cap) {
                                    (Some(p), _) => {
                                        black_box(p.encode_to_vec());
                                    }
                                    (_, Some(m)) => {
                                        black_box(capnp::serialize::write_message_to_words(m));
                                    }
                                    _ => unreachable!(),
                                },
                                "encode-prebuilt-reused-output" => {
                                    output.clear();
                                    match (&prebuilt_pb, &prebuilt_cap) {
                                        (Some(p), _) => p.encode(&mut output)?,
                                        (_, Some(m)) => {
                                            capnp::serialize::write_message(&mut output, m)?
                                        }
                                        _ => unreachable!(),
                                    }
                                    black_box(&output);
                                }
                                "decode-consume" => {
                                    black_box(codec::visit(codec, black_box(&raw))?);
                                }
                                "decode-consume-aligned" => {
                                    black_box(codec::visit_aligned(codec, black_box(&aligned))?);
                                }
                                "decode-owned" => {
                                    black_box(codec::decode(codec, black_box(&raw))?);
                                }
                                "end-to-end-cached" => {
                                    let b = codec::encode(codec, mode, black_box(&f))?;
                                    black_box(codec::visit(codec, &b)?);
                                }
                                _ => {
                                    // Both paths start at owned UTF-8 from librime; cached UTF-16 is
                                    // regenerated only for the server-conversion variant.
                                    let mut f = f.clone();
                                    if mode != TextMode::Utf8 {
                                        for t in [&mut f.text, &mut f.commit] {
                                            t.utf16 = t.utf8.encode_utf16().collect();
                                        }
                                        for c in &mut f.candidates {
                                            for t in [&mut c.label, &mut c.text, &mut c.comment] {
                                                t.utf16 = t.utf8.encode_utf16().collect();
                                            }
                                        }
                                    }
                                    let b = codec::encode(codec, mode, &f)?;
                                    // Same serialized result is consumed by UI and TIP.
                                    black_box(codec::visit(codec, &b)?);
                                    black_box(codec::visit(codec, &b)?);
                                }
                            }
                            Ok(())
                        },
                        iterations,
                    )?;
                    rows.push(MicroRow {
                        codec: codec.name().into(),
                        text_mode: mode.name().into(),
                        sample: name.clone(),
                        operation: operation.into(),
                        iterations,
                        frame_bytes: raw.len(),
                        ns_per_op: measured.0,
                        allocations_per_op: measured.1,
                        allocated_bytes_per_op: measured.2,
                    });
                }
            }
        }
    }
    Ok(rows)
}

pub fn shared_micro(iterations: usize) -> Result<Vec<MicroRow>> {
    if iterations == 0 {
        return Err("iterations must be nonzero".into());
    }
    let mut rows = Vec::new();
    for mode in [TextMode::Utf8, TextMode::Utf16Bytes] {
        for (name, frame) in samples() {
            let raw = codec::encode(Codec::Prost, mode, &frame)?;
            let input = bytes::Bytes::copy_from_slice(&raw);
            let mut framed = (raw.len() as u32).to_le_bytes().to_vec();
            framed.extend_from_slice(&raw);
            let mut scratch = crate::shared::Scratch::default();
            let mut pool = crate::shared::ReceiveBuffer::default();
            for operation in [
                "decode-vec-baseline",
                "decode-shared-fresh-scratch",
                "decode-shared-reused-scratch",
                "decode-copy-input-reused-scratch",
                "receive-pooled-consume",
            ] {
                let (ns, alloc, allocated) = measure(
                    || {
                        match operation {
                            "decode-vec-baseline" => {
                                black_box(codec::visit(Codec::Prost, &raw)?);
                            }
                            "decode-shared-fresh-scratch" => {
                                black_box(crate::shared::consume(
                                    input.clone(),
                                    &mut crate::shared::Scratch::default(),
                                )?);
                            }
                            "decode-shared-reused-scratch" => {
                                black_box(crate::shared::consume(input.clone(), &mut scratch)?);
                            }
                            "decode-copy-input-reused-scratch" => {
                                black_box(crate::shared::consume(
                                    bytes::Bytes::copy_from_slice(&raw),
                                    &mut scratch,
                                )?);
                            }
                            _ => {
                                black_box(
                                    pool.consume(&mut std::io::Cursor::new(&framed), &mut scratch)?,
                                );
                            }
                        }
                        Ok(())
                    },
                    iterations,
                )?;
                rows.push(MicroRow {
                    codec: "prost".into(),
                    text_mode: mode.name().into(),
                    sample: name.clone(),
                    operation: operation.into(),
                    iterations,
                    frame_bytes: raw.len(),
                    ns_per_op: ns,
                    allocations_per_op: alloc,
                    allocated_bytes_per_op: allocated,
                });
            }
        }
    }
    Ok(rows)
}
