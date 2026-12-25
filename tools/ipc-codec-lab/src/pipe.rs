//! Windows-only two-process harness. Overlapped I/O has separate reader/writer
//! threads; all codecs share this topology. This is not the production transport.
use crate::{
    Result,
    codec::{self, Codec},
    model::*,
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    process::{Child, Command},
    sync::{
        Arc, Barrier, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::{
            GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::*,
        System::{
            IO::{GetOverlappedResult, OVERLAPPED},
            Pipes::*,
            Threading::{CreateEventW, ResetEvent},
        },
    },
    core::PCWSTR,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
struct Pipe {
    file: File,
    event: File,
}
impl Pipe {
    fn new(file: File) -> Result<Self> {
        let event = unsafe { CreateEventW(None, true, false, None)? };
        Ok(Self {
            file,
            event: unsafe { File::from_raw_handle(event.0) },
        })
    }
    fn try_clone(&self) -> Result<Self> {
        Self::new(self.file.try_clone()?)
    }
    fn handle(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }
    fn overlapped(&self) -> std::io::Result<OVERLAPPED> {
        unsafe {
            ResetEvent(HANDLE(self.event.as_raw_handle())).map_err(win_io)?;
        }
        Ok(OVERLAPPED {
            hEvent: HANDLE(self.event.as_raw_handle()),
            ..Default::default()
        })
    }
    fn complete(
        &self,
        ov: &OVERLAPPED,
        status: windows::core::Result<()>,
    ) -> std::io::Result<usize> {
        if let Err(e) = status {
            if e.code() != windows::core::HRESULT::from_components(1, 7, 997) {
                return Err(win_io(e));
            }
        }
        let mut count = 0;
        unsafe {
            GetOverlappedResult(self.handle(), ov, &mut count, true).map_err(win_io)?;
        }
        Ok(count as usize)
    }
}
fn win_io(e: windows::core::Error) -> std::io::Error {
    std::io::Error::from_raw_os_error(e.code().0 & 0xffff)
}
impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut ov = self.overlapped()?;
        let result = unsafe { ReadFile(self.handle(), Some(buffer), None, Some(&mut ov)) };
        self.complete(&ov, result)
    }
}
impl Write for Pipe {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let mut ov = self.overlapped()?;
        let result = unsafe { WriteFile(self.handle(), Some(buffer), None, Some(&mut ov)) };
        self.complete(&ov, result)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn listen(name: &str) -> Result<Pipe> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let sddl = wide("D:P(A;;GA;;;OW)");
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
    }
    let attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let name = wide(name);
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            Some(&attrs),
        )
    };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
    }
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    let file = Pipe::new(unsafe { File::from_raw_handle(handle.0) })?;
    let mut ov = file.overlapped()?;
    let connected = unsafe { ConnectNamedPipe(handle, Some(&mut ov)) };
    if connected
        .as_ref()
        .is_err_and(|e| e.code() == windows::core::HRESULT::from_components(1, 7, 535))
    {
        return Ok(file); // ERROR_PIPE_CONNECTED
    }
    file.complete(&ov, connected)?;
    Ok(file)
}
fn connect(name: &str) -> Result<Pipe> {
    let name = wide(name);
    let start = Instant::now();
    loop {
        match unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                None,
            )
        } {
            Ok(h) => return Pipe::new(unsafe { File::from_raw_handle(h.0) }),
            Err(e) if start.elapsed() > Duration::from_secs(10) => return Err(e.into()),
            _ => thread::sleep(Duration::from_millis(2)), // Connection setup only; excluded from latency.
        }
    }
}
fn send(f: &mut impl Write, data: &[u8]) -> Result<()> {
    if data.is_empty() || data.len() > MAX_FRAME {
        return Err("invalid outgoing length".into());
    }
    f.write_all(&(data.len() as u32).to_le_bytes())?;
    f.write_all(data)?;
    Ok(())
}
fn receive(f: &mut impl Read) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    f.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err("invalid incoming length".into());
    }
    let mut data = vec![0; n];
    f.read_exact(&mut data)?;
    Ok(data)
}
fn receive_direct(f: &mut impl Read, codec: Codec) -> Result<Frame> {
    let mut len = [0; 4];
    f.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err("invalid incoming length".into());
    }
    let mut words = capnp::Word::allocate_zeroed_vec(n.div_ceil(8));
    f.read_exact(&mut capnp::Word::words_to_bytes_mut(&mut words)[..n])?;
    codec::inspect_aligned(codec, &words, n)
}

#[derive(Default)]
struct Queue {
    urgent: VecDeque<Vec<u8>>,
    latest: Option<Vec<u8>>,
    done: bool,
}
#[derive(Default)]
struct Outbox {
    state: Mutex<Queue>,
    wake: Condvar,
}
impl Outbox {
    fn push(&self, data: Vec<u8>, urgent: bool) -> Result<()> {
        let mut q = self.state.lock().unwrap();
        if q.done {
            return Ok(());
        }
        if urgent {
            if q.urgent.len() >= 64 {
                return Err("urgent queue full".into());
            }
            q.urgent.push_back(data);
        } else {
            q.latest = Some(data);
        }
        self.wake.notify_one();
        Ok(())
    }
    fn close(&self) {
        self.state.lock().unwrap().done = true;
        self.wake.notify_all();
    }
    fn finish(&self, data: Vec<u8>) {
        let mut q = self.state.lock().unwrap();
        q.urgent.push_back(data);
        q.latest = None;
        q.done = true;
        self.wake.notify_all();
    }
    fn write(&self, mut file: Pipe) -> Result<()> {
        loop {
            let data = {
                let mut q = self.state.lock().unwrap();
                while q.urgent.is_empty() && q.latest.is_none() && !q.done {
                    q = self.wake.wait(q).unwrap();
                }
                if let Some(data) = q.urgent.pop_front() {
                    Some(data)
                } else if q.done {
                    None
                } else {
                    q.latest.take()
                }
            };
            match data {
                Some(data) => send(&mut file, &data)?,
                None => return Ok(()),
            }
        }
    }
}
fn serve_connection(name: String, codec: Codec, mode: TextMode, mixed: bool) -> Result<()> {
    let mut file = listen(&name)?;
    let hello = codec::decode(codec, &receive(&mut file)?)?;
    if hello.kind != HELLO {
        return Err("missing hello".into());
    }
    let (version, caps) = negotiate(hello.key, hello.modifiers, hello.capabilities)?;
    if mode != TextMode::Utf8 && caps & UTF16_CAP == 0 {
        return Err("UTF-16 not negotiated".into());
    }
    let reply = Frame {
        version,
        kind: HELLO,
        session: hello.session,
        capabilities: caps,
        ..Default::default()
    };
    send(&mut file, &codec::encode(codec, TextMode::Utf8, &reply)?)?;
    let out = Arc::new(Outbox::default());
    let writer = {
        let out = out.clone();
        let f = file.try_clone()?;
        thread::spawn(move || out.write(f))
    };
    let stop = Arc::new(AtomicBool::new(false));
    let session = hello.session;
    let stream = if mixed {
        let out = out.clone();
        let stop = stop.clone();
        Some(thread::spawn(move || -> Result<()> {
            let mut f = Frame {
                kind: SUGGEST,
                session,
                stream: 1,
                revision: 1,
                text: Text::new("异步建议😀".repeat(1024)),
                ..Default::default()
            };
            while !stop.load(Ordering::Acquire) {
                f.seq += 1;
                out.push(codec::encode(codec, mode, &f)?, false)?;
                thread::sleep(Duration::from_millis(2));
            }
            Ok(())
        }))
    } else {
        None
    };
    let run = (|| -> Result<()> {
        loop {
            let mut f = codec::decode(codec, &receive(&mut file)?)?;
            if f.session != session {
                return Err("session mismatch".into());
            }
            if f.kind == CLOSE {
                out.finish(codec::encode(codec, mode, &f)?);
                break;
            }
            if f.kind == CANCEL {
                // This deliberately delayed old result exercises receiver-side
                // invalidation even if cancellation races a writer already in flight.
                let stale = Frame {
                    kind: SUGGEST,
                    session,
                    stream: 1,
                    revision: f.revision.saturating_sub(1),
                    seq: f.cancel,
                    ..Default::default()
                };
                out.push(codec::encode(codec, mode, &stale)?, true)?;
            } else if f.kind != KEY {
                return Err("unexpected request".into());
            }
            f.kind = UPDATE;
            f.handled = true;
            f.text = Text::new("你好😀");
            f.cursor = 4;
            out.push(codec::encode(codec, mode, &f)?, true)?;
        }
        Ok(())
    })();
    stop.store(true, Ordering::Release);
    if let Some(t) = stream {
        t.join().map_err(|_| "stream panic")??;
    }
    out.close();
    writer.join().map_err(|_| "writer panic")??;
    run
}
pub fn server(
    prefix: &str,
    codec: Codec,
    mode: TextMode,
    clients: usize,
    mixed: bool,
) -> Result<()> {
    let threads: Vec<_> = (0..clients)
        .map(|i| {
            let name = format!(r"\\.\pipe\{prefix}-{i}");
            thread::spawn(move || serve_connection(name, codec, mode, mixed))
        })
        .collect();
    for t in threads {
        t.join().map_err(|_| "server panic")??;
    }
    Ok(())
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[derive(Default)]
struct ClientResult {
    ns: Vec<u64>,
    events: usize,
    stale: usize,
}
#[derive(Serialize)]
pub struct PipeResult {
    codec: String,
    text_mode: String,
    clients: usize,
    iterations_per_client: usize,
    mixed: bool,
    direct_receive: bool,
    shared_receive: bool,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    worst_client_p99_us: f64,
    elapsed_ms: f64,
    accepted_events: usize,
    stale_events_rejected: usize,
    topology: &'static str,
}
fn percentile(sorted: &[u64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize] as f64 / 1000.
}
fn client(
    name: String,
    codec: Codec,
    mode: TextMode,
    n: usize,
    barrier: Arc<Barrier>,
    mixed: bool,
    direct: bool,
    shared: bool,
) -> Result<ClientResult> {
    let mut file = connect(&name)?;
    let session = name
        .rsplit('-')
        .next()
        .ok_or("missing client index")?
        .parse::<u64>()?
        + 1;
    let hello = Frame {
        kind: HELLO,
        session,
        key: 1,
        modifiers: 2,
        capabilities: KNOWN_CAPS,
        ..Default::default()
    };
    send(&mut file, &codec::encode(codec, TextMode::Utf8, &hello)?)?;
    let hello = codec::decode(codec, &receive(&mut file)?)?;
    if hello.kind != HELLO || hello.version != VERSION || hello.session != session {
        return Err("handshake mismatch".into());
    }
    let mut reader = file.try_clone()?;
    let (tx, rx) = mpsc::sync_channel(64);
    let read_thread = thread::spawn(move || -> Result<()> {
        let mut pool = crate::shared::ReceiveBuffer::default();
        let mut scratch = crate::shared::Scratch::default();
        loop {
            let f = if shared {
                pool.consume(&mut reader, &mut scratch)?
            } else if direct {
                receive_direct(&mut reader, codec)?
            } else {
                let f = codec::decode(codec, &receive(&mut reader)?)?;
                std::hint::black_box(codec::consume_owned(&f)?);
                f
            };
            let close = f.kind == CLOSE;
            if tx.send(f).is_err() {
                return Ok(());
            }
            if close {
                return Ok(());
            }
        }
    });
    barrier.wait();
    let mut result = ClientResult::default();
    let mut request = Frame {
        session,
        ..Default::default()
    };
    let run = (|| -> Result<()> {
        for i in 0..n + 50 {
            let measured = i >= 50;
            request.seq += 1;
            request.kind = if mixed && i == 50 + n / 2 {
                CANCEL
            } else {
                KEY
            };
            if request.kind == CANCEL {
                request.revision += 1;
                request.cancel = request.seq;
            }
            let started = Instant::now();
            send(&mut file, &codec::encode(codec, mode, &request)?)?;
            loop {
                let f = rx.recv_timeout(Duration::from_secs(10))?;
                if f.kind == SUGGEST {
                    if f.session == request.session
                        && f.revision == request.revision
                        && f.stream == 1
                    {
                        result.events += 1;
                    } else {
                        result.stale += 1;
                    }
                } else {
                    if f.kind != UPDATE || f.seq != request.seq || f.session != request.session {
                        return Err("misrouted or duplicate response".into());
                    }
                    if measured {
                        result.ns.push(started.elapsed().as_nanos() as u64);
                    }
                    // Synthetic no-op host edit in this harness only. A real
                    // TIP must advance this after successful host application,
                    // never merely after pipe receipt or decoding.
                    request.applied = f.seq;
                    break;
                }
            }
        }
        request.kind = CLOSE;
        send(&mut file, &codec::encode(codec, mode, &request)?)?;
        while rx.recv_timeout(Duration::from_secs(10))?.kind != CLOSE {}
        Ok(())
    })();
    if run.is_err() {
        // Unblock the dedicated reader on failure before joining.
        let _ = unsafe { windows::Win32::System::IO::CancelIoEx(file.handle(), None) };
    }
    drop(rx);
    drop(file);
    read_thread.join().map_err(|_| "reader panic")??;
    run?;
    if mixed && result.stale == 0 {
        return Err("cancellation fixture was not observed".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_rejects_lengths_and_truncated_bodies() {
        for n in [0u32, MAX_FRAME as u32 + 1] {
            assert!(receive(&mut std::io::Cursor::new(n.to_le_bytes())).is_err());
        }
        assert!(receive(&mut std::io::Cursor::new([3, 0, 0, 0, 1])).is_err());
        let mut raw = Vec::new();
        send(&mut raw, &[1, 2, 3]).unwrap();
        assert_eq!(receive(&mut std::io::Cursor::new(raw)).unwrap(), [1, 2, 3]);
    }
}
pub fn benchmark(
    codec: Codec,
    mode: TextMode,
    clients: usize,
    n: usize,
    mixed: bool,
    server_exe: &str,
    direct: bool,
    shared: bool,
) -> Result<PipeResult> {
    if shared && (!direct || !matches!(codec, Codec::Prost)) {
        return Err("--shared requires --codec prost --direct".into());
    }
    if clients == 0 || clients > 64 || n == 0 {
        return Err("clients must be 1..=64; iterations > 0".into());
    }
    let prefix = format!(
        "rime-toy-codec-lab-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let exe = if server_exe.is_empty() {
        std::env::current_exe()?
    } else {
        server_exe.into()
    };
    let mut command = Command::new(exe);
    command.args([
        "server",
        "--prefix",
        &prefix,
        "--codec",
        codec.name(),
        "--text",
        mode.name(),
        "--clients",
        &clients.to_string(),
    ]);
    if mixed {
        command.arg("--mixed");
    }
    let mut child = ChildGuard(command.spawn()?);
    let barrier = Arc::new(Barrier::new(clients));
    let start = Instant::now();
    let ts: Vec<_> = (0..clients)
        .map(|i| {
            let name = format!(r"\\.\pipe\{prefix}-{i}");
            let barrier = barrier.clone();
            thread::spawn(move || client(name, codec, mode, n, barrier, mixed, direct, shared))
        })
        .collect();
    let mut all = Vec::new();
    let mut worst: f64 = 0.;
    let mut events = 0;
    let mut stale = 0;
    for t in ts {
        let mut r = t.join().map_err(|_| "client panic")??;
        r.ns.sort_unstable();
        worst = worst.max(percentile(&r.ns, 0.99));
        all.extend(r.ns);
        events += r.events;
        stale += r.stale;
    }
    if !child.0.wait()?.success() {
        return Err("server failed".into());
    }
    all.sort_unstable();
    Ok(PipeResult {
        codec: codec.name().into(),
        text_mode: mode.name().into(),
        clients,
        iterations_per_client: n,
        mixed,
        direct_receive: direct,
        shared_receive: shared,
        p50_us: percentile(&all, 0.5),
        p95_us: percentile(&all, 0.95),
        p99_us: percentile(&all, 0.99),
        max_us: percentile(&all, 1.),
        worst_client_p99_us: worst,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.,
        accepted_events: events,
        stale_events_rejected: stale,
        topology: "two processes; per-client overlapped full-duplex byte pipe; reader + bounded priority writer; shared extension link",
    })
}
