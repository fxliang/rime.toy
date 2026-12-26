//! Negotiated Protobuf UI protocol over local overlapped named pipes.
//! Host/view methods only access mailboxes, never wait for the peer.

use super::overlapped::{Event, Operation, raw, win_io};
#[cfg(test)]
use super::ui_protocol::wire;
use super::ui_protocol::{self as protocol, Body, Decoder, Payload};
use crate::protocol::model::UiModel;
use crate::protocol::view::{
    HostUiPort, UiControlRequest, UiControlResponse, UiIntent, UiLinkError, UiPresentation,
    ViewHostPort,
};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::{
    Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
    PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::WaitForMultipleObjects;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
use windows::core::PCWSTR;

const MAX_INTENTS: usize = 64;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Mailbox {
    presentation: Option<UiPresentation>,
    reload_config: bool,
    model: Option<UiModel>,
    intents: VecDeque<UiIntent>,
    control_requests: VecDeque<UiControlRequest>,
    control_responses: VecDeque<UiControlResponse>,
}

struct Shared {
    activity: Event,
    mailbox: Mutex<Mailbox>,
    stop: AtomicBool,
    disconnected: AtomicBool,
    shutdown: AtomicBool,
    expected_peer: AtomicU32,
    wake_thread: u32,
    wake_message: u32,
}

impl Shared {
    fn wake(&self) {
        // Notification failure cannot block the transport or input result.
        let _ = unsafe {
            PostThreadMessageW(self.wake_thread, self.wake_message, WPARAM(0), LPARAM(0))
        };
    }
}

struct Worker {
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    fn notify(&self) {
        self.shared.activity.signal();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _stop = crate::startup::span("ipc.worker.stop_and_join");
        self.shared.stop.store(true, Ordering::Release);
        self.notify();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub struct PipeHostPort(Worker);
pub struct PipeViewPort(Worker);

fn link_error(message: impl ToString) -> UiLinkError {
    UiLinkError {
        message: message.to_string(),
    }
}

fn shared(thread: u32, message: u32, peer: u32) -> io::Result<Arc<Shared>> {
    Ok(Arc::new(Shared {
        activity: Event::new(false)?,
        mailbox: Mutex::new(Mailbox::default()),
        stop: AtomicBool::new(false),
        disconnected: AtomicBool::new(false),
        shutdown: AtomicBool::new(false),
        expected_peer: AtomicU32::new(peer),
        wake_thread: thread,
        wake_message: message,
    }))
}

impl PipeHostPort {
    pub fn create(name: &str, thread: u32, message: u32) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let sddl: Vec<u16> = "D:P(A;;GA;;;OW)".encode_utf16().chain(Some(0)).collect();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(win_io)?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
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
        let create_error = io::Error::last_os_error();
        let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(create_error);
        }
        let pipe = unsafe { File::from_raw_handle(handle.0) };
        let shared = shared(thread, message, 0)?;
        let state = shared.clone();
        let join = thread::Builder::new()
            .name("ui-pipe-host".into())
            .spawn(move || {
                if let Err(error) = server(pipe, &state) {
                    eprintln!("host IPC: {error}");
                }
                state.disconnected.store(true, Ordering::Release);
                state.wake();
            })?;
        Ok(Self(Worker {
            shared,
            join: Some(join),
        }))
    }

    pub fn expect_process(&self, pid: u32) {
        self.0.shared.expected_peer.store(pid, Ordering::Release);
        self.0.notify();
    }

    pub fn shutdown(&self) {
        self.0.shared.shutdown.store(true, Ordering::Release);
        self.0.notify();
    }
}

impl HostUiPort for PipeHostPort {
    fn try_presentation(&mut self) -> Result<Option<UiPresentation>, UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI transport stopped"));
        }
        Ok(self
            .0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .presentation
            .take())
    }
    fn reload_config(&mut self) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI transport stopped"));
        }
        self.0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .reload_config = true;
        self.0.notify();
        Ok(())
    }
    fn send_control(&mut self, request: UiControlRequest) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI transport stopped"));
        }
        self.0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .control_requests
            .push_back(request);
        self.0.notify();
        Ok(())
    }
    fn try_control_response(&mut self) -> Result<Option<UiControlResponse>, UiLinkError> {
        Ok(self
            .0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .control_responses
            .pop_front())
    }
    fn publish_model(&mut self, model: UiModel) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI transport stopped"));
        }
        self.0.shared.mailbox.lock().map_err(link_error)?.model = Some(model);
        self.0.notify();
        Ok(())
    }

    fn try_intent(&mut self) -> Result<Option<UiIntent>, UiLinkError> {
        Ok(self
            .0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .intents
            .pop_front())
    }
}

impl PipeViewPort {
    pub fn connect(name: String, parent: u32, thread: u32, message: u32) -> io::Result<Self> {
        let shared = shared(thread, message, parent)?;
        let state = shared.clone();
        let join = thread::Builder::new()
            .name("ui-pipe-view".into())
            .spawn(move || {
                if let Err(error) = client(&name, &state) {
                    eprintln!("UI IPC: {error}");
                }
                state.disconnected.store(true, Ordering::Release);
                state.wake();
            })?;
        Ok(Self(Worker {
            shared,
            join: Some(join),
        }))
    }
}

impl ViewHostPort for PipeViewPort {
    fn publish_presentation(&mut self, presentation: UiPresentation) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI host disconnected"));
        }
        self.0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .presentation = Some(presentation);
        self.0.notify();
        Ok(())
    }
    fn take_config_reload(&mut self) -> Result<bool, UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI host disconnected"));
        }
        Ok(std::mem::take(
            &mut self
                .0
                .shared
                .mailbox
                .lock()
                .map_err(link_error)?
                .reload_config,
        ))
    }
    fn try_control_request(&mut self) -> Result<Option<UiControlRequest>, UiLinkError> {
        Ok(self
            .0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .control_requests
            .pop_front())
    }
    fn send_control_response(&mut self, response: UiControlResponse) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI host disconnected"));
        }
        self.0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .control_responses
            .push_back(response);
        self.0.notify();
        Ok(())
    }
    fn try_model(&mut self) -> Result<Option<UiModel>, UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI host disconnected"));
        }
        Ok(self
            .0
            .shared
            .mailbox
            .lock()
            .map_err(link_error)?
            .model
            .take())
    }

    fn send_intent(&mut self, intent: UiIntent) -> Result<(), UiLinkError> {
        if self.0.shared.disconnected.load(Ordering::Acquire) {
            return Err(link_error("UI host disconnected"));
        }
        let mut mailbox = self.0.shared.mailbox.lock().map_err(link_error)?;
        if mailbox.intents.len() >= MAX_INTENTS {
            return Err(link_error("UI action queue full"));
        }
        mailbox.intents.push_back(intent);
        drop(mailbox);
        self.0.notify();
        Ok(())
    }
}

fn wait(handles: &[HANDLE], deadline: Option<Instant>) -> io::Result<()> {
    let milliseconds = deadline.map_or(u32::MAX, |d| {
        d.saturating_duration_since(Instant::now())
            .as_millis()
            .saturating_add(1)
            .min(u32::MAX as u128 - 1) as u32
    });
    if unsafe { WaitForMultipleObjects(handles, false, milliseconds) } == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn accept_connection(pipe: &File, shared: &Shared) -> io::Result<()> {
    let mut connection = Operation::new(pipe)?;
    connection.connect()?;
    while connection.active() && !shared.stop.load(Ordering::Acquire) {
        if connection.poll()?.is_some() {
            break;
        }
        wait(&[shared.activity.handle(), connection.event()], None)?;
    }
    Ok(())
}

fn server(pipe: File, shared: &Shared) -> io::Result<()> {
    let mut connection_wait = Some(crate::startup::span("ipc.host.wait_for_ui"));
    while !shared.stop.load(Ordering::Acquire) {
        if let Err(error) = accept_connection(&pipe, shared) {
            // A client may close before ConnectNamedPipe is submitted or
            // completed. Reset this instance and keep accepting the next peer.
            if matches!(error.raw_os_error(), Some(109 | 232 | 233)) {
                let _ = unsafe { DisconnectNamedPipe(raw(&pipe)) };
                continue;
            }
            return Err(error);
        }
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        {
            let mut pid = 0;
            let expected = shared.expected_peer.load(Ordering::Acquire);
            let authenticated = expected != 0
                && unsafe { GetNamedPipeClientProcessId(raw(&pipe), &mut pid) }.is_ok()
                && pid == expected;
            if authenticated {
                drop(connection_wait.take());
                crate::startup::event(format_args!("IPC HOST CONNECTED ui_pid={pid}"));
                if let Err(error) = exchange(&pipe, shared, true) {
                    crate::startup::event(format_args!("IPC HOST DISCONNECTED {error}"));
                    eprintln!("host IPC: {error}");
                }
            }
            let _ = unsafe { DisconnectNamedPipe(raw(&pipe)) };
            if let Ok(mut mailbox) = shared.mailbox.lock() {
                mailbox.intents.clear();
                mailbox.presentation = None;
            }
        }
        if shared.shutdown.load(Ordering::Acquire) {
            return Ok(());
        }
    }
    Ok(())
}

fn client(name: &str, shared: &Shared) -> io::Result<()> {
    let connection_wait = crate::startup::span("ipc.ui.connect");
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let pipe = loop {
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let result = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        if let Ok(handle) = result {
            break unsafe { File::from_raw_handle(handle.0) };
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "UI host unavailable",
            ));
        }
        wait(
            &[shared.activity.handle()],
            Some((Instant::now() + Duration::from_millis(8)).min(deadline)),
        )?;
    };
    let mut pid = 0;
    unsafe {
        GetNamedPipeServerProcessId(raw(&pipe), &mut pid)?;
    }
    if pid != shared.expected_peer.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "wrong UI host process",
        ));
    }
    drop(connection_wait);
    crate::startup::event(format_args!("IPC UI CONNECTED host_pid={pid}"));
    exchange(&pipe, shared, false)
}

fn exchange(pipe: &File, shared: &Shared, host: bool) -> io::Result<()> {
    static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);
    let mut epoch = if host {
        NEXT_EPOCH
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| protocol::invalid("connection epochs exhausted"))?
    } else {
        0
    };
    let mut decoder = Decoder::default();
    let mut reader = Operation::new(pipe)?;
    let mut writer = Operation::new(pipe)?;
    let mut outgoing = if host { None } else { Some(protocol::hello()) };
    let mut offset = 0;
    let mut last_revision = None;
    let mut received_revision = None;
    let mut first_model_received = false;
    let mut ready = false;
    let handshake_deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut write_deadline = None;
    let mut read_deadline = None;
    let mut closing = false;
    let mut close_deadline = None;
    while !shared.stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if !ready && !closing && now >= handshake_deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "UI handshake timed out",
            ));
        }
        if write_deadline.is_some_and(|d| now >= d) || read_deadline.is_some_and(|d| now >= d) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "UI frame I/O timed out",
            ));
        }
        if close_deadline.is_some_and(|d| now >= d) {
            return Ok(());
        }
        if let Some(written) = writer.poll()? {
            if written == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "UI pipe write returned zero",
                ));
            }
            offset += written;
            if offset == writer.len() {
                writer.buffer_mut().clear();
                offset = 0;
                write_deadline = None;
                if closing {
                    close_deadline = Some(Instant::now() + Duration::from_millis(500));
                }
            }
        }
        if !writer.active() && writer.len() == 0 && outgoing.is_none() && ready {
            let payload = if closing {
                None
            } else if host && shared.shutdown.load(Ordering::Acquire) {
                closing = true;
                Some(Payload::Shutdown)
            } else {
                let mut mailbox = shared
                    .mailbox
                    .lock()
                    .map_err(|_| io::Error::other("poisoned IPC mailbox"))?;
                if host && std::mem::take(&mut mailbox.reload_config) {
                    Some(Payload::ReloadConfig)
                } else if host {
                    mailbox
                        .control_requests
                        .pop_front()
                        .map(Payload::ControlRequest)
                        .or_else(|| {
                            mailbox
                                .model
                                .as_ref()
                                .filter(|m| Some(m.revision) != last_revision)
                                .map(|m| {
                                    last_revision = Some(m.revision);
                                    Payload::Model(Box::new(m.clone()))
                                })
                        })
                } else {
                    mailbox
                        .presentation
                        .take()
                        .map(Payload::Presentation)
                        .or_else(|| {
                            mailbox
                                .control_responses
                                .pop_front()
                                .map(Payload::ControlResponse)
                        })
                        .or_else(|| mailbox.intents.pop_front().map(Payload::Intent))
                }
            };
            outgoing = payload.map(|p| protocol::frame(p, epoch)).transpose()?;
        }
        if !writer.active() {
            if let Some(frame) = outgoing.take() {
                protocol::encode(&frame, writer.buffer_mut())?;
                offset = 0;
            }
            if writer.len() != 0 {
                write_deadline.get_or_insert(Instant::now() + WRITE_TIMEOUT);
                writer.write(offset)?;
            }
        }
        let count = match reader.poll() {
            Err(e) if matches!(e.raw_os_error(), Some(109 | 232)) => {
                decoder.finish()?;
                return if closing { Ok(()) } else { Err(e) };
            }
            result => result?,
        };
        let received = count.is_some();
        if let Some(count) = count {
            if count == 0 {
                decoder.finish()?;
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "UI peer closed"));
            }
            if decoder.is_empty() {
                read_deadline = Some(Instant::now() + FRAME_TIMEOUT);
            }
            decoder.push(&reader.data()[..count])?;
            while let Some(frame) = decoder.next()? {
                if closing {
                    continue;
                }
                if !ready {
                    if host {
                        let welcome = protocol::accept_hello(frame, epoch)?;
                        closing = matches!(welcome.body, Some(Body::Rejected(_)));
                        ready = !closing;
                        outgoing = Some(welcome);
                    } else {
                        epoch = protocol::accept_welcome(frame)?;
                        ready = true;
                        // Host publishes its retained latest snapshot after every
                        // handshake; do not request a duplicate large startup frame.
                    }
                    if ready {
                        crate::startup::event(format_args!(
                            "IPC NEGOTIATED protocol=ui.v1 epoch={epoch} host={host}"
                        ));
                    }
                    continue;
                }
                let payload = protocol::established(frame, epoch, host)?;
                let mut mailbox = shared
                    .mailbox
                    .lock()
                    .map_err(|_| io::Error::other("poisoned IPC mailbox"))?;
                match payload {
                    Payload::Presentation(presentation)
                        if host && presentation.navigation.is_valid() =>
                    {
                        mailbox.presentation = Some(presentation);
                    }
                    Payload::ControlRequest(request) if !host => {
                        mailbox.control_requests.push_back(request);
                    }
                    Payload::ControlResponse(response) if host => {
                        mailbox.control_responses.push_back(response);
                    }
                    Payload::ReloadConfig if !host => mailbox.reload_config = true,
                    Payload::Model(model) if !host => {
                        if !first_model_received {
                            first_model_received = true;
                            crate::startup::event(format_args!(
                                "IPC UI FIRST MODEL RECEIVED revision={}",
                                model.revision
                            ));
                        }
                        if received_revision.is_none_or(|r| model.revision > r) {
                            received_revision = Some(model.revision);
                            mailbox.model = Some(*model);
                        }
                    }
                    Payload::Intent(intent) if host && mailbox.intents.len() < MAX_INTENTS => {
                        mailbox.intents.push_back(intent)
                    }
                    Payload::Shutdown if !host => return Ok(()),
                    Payload::RequestSnapshot if host => last_revision = None,
                    _ => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "unexpected IPC message",
                        ));
                    }
                }
                drop(mailbox);
                shared.wake();
            }
            if decoder.is_empty() {
                read_deadline = None;
            }
        }
        if !reader.active() {
            reader.read()?;
        }
        // Wake on producer notification or either completion. No periodic poll
        // delay on input/UI traffic; only explicit protocol deadlines time out.
        let handles = [shared.activity.handle(), reader.event(), writer.event()];
        let handle_count = if writer.active() { 3 } else { 2 };
        let deadline = [
            if !ready && !closing {
                Some(handshake_deadline)
            } else {
                None
            },
            write_deadline,
            read_deadline,
            close_deadline,
        ]
        .into_iter()
        .flatten()
        .min();
        // A newly decoded Hello/Welcome/request may have prepared work after
        // the write scheduling above. Loop once to submit it before waiting.
        if received || (outgoing.is_some() && !writer.active()) {
            continue;
        }
        wait(&handles[..handle_count], deadline)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RawPeer {
        pipe: File,
        decoder: Decoder,
    }
    impl RawPeer {
        fn connect(name: &str) -> Self {
            let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let mut handle = None;
            wait_until(|| {
                handle = unsafe {
                    CreateFileW(
                        PCWSTR(name.as_ptr()),
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        FILE_SHARE_MODE(0),
                        None,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                        None,
                    )
                }
                .ok();
                handle.is_some()
            });
            Self {
                pipe: unsafe { File::from_raw_handle(handle.unwrap().0) },
                decoder: Decoder::default(),
            }
        }
        fn send(&self, frame: wire::Frame) {
            let mut op = Operation::new(&self.pipe).unwrap();
            protocol::encode(&frame, op.buffer_mut()).unwrap();
            let mut offset = 0;
            while offset < op.len() {
                op.write(offset).unwrap();
                let mut count = None;
                wait_until(|| {
                    count = op.poll().unwrap();
                    count.is_some()
                });
                offset += count.unwrap();
            }
        }
        fn receive(&mut self) -> wire::Frame {
            loop {
                if let Some(f) = self.decoder.next().unwrap() {
                    return f;
                }
                let mut op = Operation::new(&self.pipe).unwrap();
                op.read().unwrap();
                let mut count = None;
                wait_until(|| {
                    count = op.poll().unwrap();
                    count.is_some()
                });
                assert_ne!(count.unwrap(), 0);
                self.decoder.push(&op.data()[..count.unwrap()]).unwrap();
            }
        }
        fn handshake(&mut self) -> u64 {
            self.send(protocol::hello());
            protocol::accept_welcome(self.receive()).unwrap()
        }
    }
    fn raw_pair(label: &str) -> (PipeHostPort, String) {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            r"\\.\pipe\rime.toy.raw.{label}.{}.{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        );
        let host = PipeHostPort::create(&name, 0, 0).unwrap();
        host.expect_process(std::process::id());
        (host, name)
    }
    #[test]
    fn rejected_handshake_then_reconnect_gets_latest_snapshot_and_new_epoch() {
        let (mut host, name) = raw_pair("reconnect");
        host.publish_model(UiModel {
            revision: 42,
            ..Default::default()
        })
        .unwrap();
        {
            let mut peer = RawPeer::connect(&name);
            let mut hello = protocol::hello();
            let Some(Body::Hello(h)) = &mut hello.body else {
                panic!()
            };
            h.min_version = 2;
            peer.send(hello);
            assert!(matches!(
                peer.receive().body,
                Some(Body::Rejected(wire::Rejected { code: 1 }))
            ));
        }
        let epoch = {
            let mut peer = RawPeer::connect(&name);
            let epoch = peer.handshake();
            assert!(matches!(
                peer.receive().body,
                Some(Body::Snapshot(wire::Snapshot { revision: 42, .. }))
            ));
            peer.send(
                protocol::frame(
                    Payload::Presentation(UiPresentation {
                        revision: 42,
                        navigation: Default::default(),
                    }),
                    epoch,
                )
                .unwrap(),
            );
            wait_until(|| host.try_presentation().unwrap().is_some());
            epoch
        };
        host.publish_model(UiModel {
            revision: 43,
            ..Default::default()
        })
        .unwrap();
        let mut peer = RawPeer::connect(&name);
        let next = peer.handshake();
        assert_ne!(next, epoch);
        assert!(matches!(
            peer.receive().body,
            Some(Body::Snapshot(wire::Snapshot { revision: 43, .. }))
        ));
        peer.send(
            protocol::frame(
                Payload::Intent(UiIntent {
                    revision: 43,
                    action: crate::UiAction::SelectCandidate(0),
                }),
                epoch,
            )
            .unwrap(),
        );
        // A stale action closes only this connection and never enters the inbox.
        let mut op = Operation::new(&peer.pipe).unwrap();
        if op.read().is_ok() {
            wait_until(|| matches!(op.poll(), Err(_) | Ok(Some(0))));
        }
        assert!(host.try_intent().unwrap().is_none());
    }
    #[test]
    fn slow_reader_does_not_block_actions_or_worker_cancellation() {
        let (mut host, name) = raw_pair("slow");
        let mut peer = RawPeer::connect(&name);
        let epoch = peer.handshake();
        let mut m = UiModel {
            revision: 77,
            ..Default::default()
        };
        m.context.preedit = crate::Text::new("字".repeat(300_000));
        host.publish_model(m).unwrap();
        // Leave the much larger-than-pipe snapshot unread; the opposite
        // direction must still deliver and cancellation must reap pending I/O.
        peer.send(
            protocol::frame(
                Payload::Intent(UiIntent {
                    revision: 77,
                    action: crate::UiAction::SelectCandidate(0),
                }),
                epoch,
            )
            .unwrap(),
        );
        wait_until(|| host.try_intent().unwrap().is_some());
        let start = Instant::now();
        drop(host);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn disconnect_discards_queued_actions_and_presentation_before_reconnect() {
        let (mut host, name) = raw_pair("discard");
        {
            let mut peer = RawPeer::connect(&name);
            let epoch = peer.handshake();
            peer.send(
                protocol::frame(
                    Payload::Intent(UiIntent {
                        revision: 1,
                        action: crate::UiAction::SelectCandidate(0),
                    }),
                    epoch,
                )
                .unwrap(),
            );
            peer.send(
                protocol::frame(
                    Payload::Presentation(UiPresentation {
                        revision: 1,
                        navigation: Default::default(),
                    }),
                    epoch,
                )
                .unwrap(),
            );
            wait_until(|| {
                let mailbox = host.0.shared.mailbox.lock().unwrap();
                mailbox.intents.len() == 1 && mailbox.presentation.is_some()
            });
        }
        wait_until(|| {
            let mailbox = host.0.shared.mailbox.lock().unwrap();
            mailbox.intents.is_empty() && mailbox.presentation.is_none()
        });
        let mut peer = RawPeer::connect(&name);
        peer.handshake();
        assert!(host.try_intent().unwrap().is_none());
        assert!(host.try_presentation().unwrap().is_none());
        host.publish_model(UiModel {
            revision: 2,
            ..Default::default()
        })
        .unwrap();
        assert!(matches!(
            peer.receive().body,
            Some(Body::Snapshot(wire::Snapshot { revision: 2, .. }))
        ));
    }
    #[test]
    fn peers_closing_before_hello_do_not_stop_the_listener() {
        let (mut host, name) = raw_pair("early-close");
        for _ in 0..8 {
            drop(RawPeer::connect(&name));
        }
        host.publish_model(UiModel {
            revision: 9,
            ..Default::default()
        })
        .unwrap();
        let mut peer = RawPeer::connect(&name);
        peer.handshake();
        assert!(matches!(
            peer.receive().body,
            Some(Body::Snapshot(wire::Snapshot { revision: 9, .. }))
        ));
    }
    #[test]
    fn mismatched_os_peer_identity_cannot_deliver_a_model() {
        for wrong_host in [false, true] {
            let (mut host, name) = raw_pair("identity");
            let wrong = std::process::id().wrapping_add(1);
            if !wrong_host {
                host.expect_process(wrong);
            }
            host.publish_model(UiModel {
                revision: 1,
                ..Default::default()
            })
            .unwrap();
            let parent = if wrong_host {
                wrong
            } else {
                std::process::id()
            };
            let mut view = PipeViewPort::connect(name, parent, 0, 0).unwrap();
            wait_until(|| match view.try_model() {
                Ok(None) => false,
                Ok(Some(_)) => panic!("unauthenticated peer received a model"),
                Err(_) => true,
            });
            assert!(host.try_intent().unwrap().is_none());
        }
    }
    #[cfg(feature = "ui-runtime")]
    #[test]
    #[ignore = "requires RIME_TEST_UI_EXE pointing to a built standalone UI"]
    fn standalone_ui_snapshot_reload_switch_and_shutdown() {
        use crate::host::ui_process::UiProcess;
        let source = std::path::PathBuf::from(
            std::env::var_os("RIME_TEST_UI_EXE").expect("RIME_TEST_UI_EXE"),
        );
        for backend in crate::ui::requirements::BACKENDS
            .into_iter()
            .chain(["wasm:example.horizontal", "wasm:example.vertical"])
        {
            if !backend.starts_with("wasm:") && crate::ui::requirements::check(backend).is_err() {
                println!("UI smoke skipped on unsupported OS: {backend}");
                continue;
            }
            println!("UI v1 smoke starting: {backend}");
            let serial = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir()
                .join(format!("rime-ui-v1-smoke-{}-{serial}", std::process::id()));
            std::fs::create_dir(&directory).unwrap();
            struct Cleanup(std::path::PathBuf);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    let _ = std::fs::remove_dir_all(&self.0);
                }
            }
            let _cleanup = Cleanup(directory.clone());
            let executable = directory.join("rime.toy.ui.exe");
            std::fs::copy(&source, &executable).unwrap();
            for name in ["example.horizontal", "example.vertical"] {
                let package = directory.join("backend").join(name);
                std::fs::create_dir_all(&package).unwrap();
                for file in ["backend.toml", "ui.wasm"] {
                    std::fs::copy(
                        source
                            .parent()
                            .unwrap()
                            .join("backend")
                            .join(name)
                            .join(file),
                        package.join(file),
                    )
                    .unwrap();
                }
            }
            let dll = source.parent().unwrap().join("rime.dll");
            if dll.exists() {
                std::fs::copy(dll, directory.join("rime.dll")).unwrap();
            }
            let config = include_str!("../../rime.toy.ui.toml.example").replacen(
                "backend = \"legacy\"",
                &format!("backend = \"{backend}\""),
                1,
            );
            std::fs::write(directory.join("rime.toy.ui.toml"), &config).unwrap();
            let name = format!(
                r"\\.\pipe\rime.toy.ui-smoke.{}.{serial}",
                std::process::id()
            );
            let mut host = PipeHostPort::create(&name, 0, 0).unwrap();
            let mut child = UiProcess::new().unwrap();
            child
                .start(&executable, &name, |pid| host.expect_process(pid))
                .unwrap();
            host.publish_model(UiModel {
                revision: 1,
                ..Default::default()
            })
            .unwrap();
            // Empty context hides the window. Feedback proves the real UI event
            // loop consumed and presented it, without exercising desktop input.
            wait_until(|| {
                assert!(!child.exited(), "standalone UI exited during startup");
                host.try_presentation()
                    .unwrap()
                    .is_some_and(|p| p.revision == 1)
            });
            println!("UI v1 smoke snapshot received: {backend}");
            host.reload_config().unwrap();
            wait_until(|| {
                assert!(!child.exited(), "standalone UI exited during reload");
                host.try_presentation()
                    .unwrap()
                    .is_some_and(|p| p.revision == 1)
            });
            println!("UI v1 smoke reload received: {backend}");
            if backend == "eleven" || backend.starts_with("wasm:") {
                // Empty snapshots cannot catch scene/service borrow conflicts.
                // Keep candidates live while switching away from and back to
                // eleven, and require presentation feedback from the child.
                let mut model = UiModel {
                    revision: 2,
                    input_position: Some(crate::protocol::model::Rect {
                        x: 20.0,
                        y: 20.0,
                        width: 1.0,
                        height: 20.0,
                    }),
                    ..Default::default()
                };
                model.context.preedit = crate::protocol::model::Text::new("hou");
                model
                    .context
                    .candidates
                    .push(crate::protocol::model::Candidate {
                        label: "1".into(),
                        text: "候选".into(),
                        comment: "candidate".into(),
                    });
                host.publish_model(model).unwrap();
                wait_until(|| {
                    assert!(!child.exited(), "eleven exited while presenting candidates");
                    host.try_presentation()
                        .unwrap()
                        .is_some_and(|p| p.revision == 2)
                });
                for (request_id, next) in [(101, "win10"), (102, backend)] {
                    host.send_control(crate::protocol::view::UiControlRequest {
                        request_id,
                        action: "set_active_backend".into(),
                        backend: next.into(),
                        payload: None,
                    })
                    .unwrap();
                    wait_until(|| {
                        assert!(
                            !child.exited(),
                            "UI exited during candidate backend switch to {next}"
                        );
                        host.try_control_response()
                            .unwrap()
                            .is_some_and(|response| {
                                assert!(response.success, "{:?}", response.error);
                                assert_eq!(response.backend, next);
                                response.request_id == request_id
                            })
                    });
                    wait_until(|| {
                        assert!(
                            !child.exited(),
                            "UI exited while presenting candidates after switching to {next}"
                        );
                        host.try_presentation()
                            .unwrap()
                            .is_some_and(|p| p.revision == 2)
                    });
                }
                host.publish_model(UiModel {
                    revision: 3,
                    ..Default::default()
                })
                .unwrap();
                wait_until(|| {
                    assert!(!child.exited(), "UI exited while hiding candidates");
                    host.try_presentation()
                        .unwrap()
                        .is_some_and(|p| p.revision == 3)
                });
                println!("UI v1 live candidate switch smoke passed: {backend}");
            }
            assert!(
                child.shutdown(|| host.shutdown(), 2000),
                "standalone UI failed graceful shutdown"
            );
            println!("UI v1 smoke passed: {backend}");
        }
    }

    #[test]
    fn named_pipe_roundtrip_across_processes() {
        use crate::protocol::view::UiAction;
        use std::os::windows::process::CommandExt;
        let name = format!(r"\\.\pipe\rime.toy.process-test.{}", std::process::id());
        let mut host = PipeHostPort::create(&name, 0, 0).unwrap();
        let peer = std::env::var_os("RIME_TEST_PEER_EXE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::current_exe().unwrap());
        let mut child = std::process::Command::new(peer)
            .args([
                "--exact",
                "transport::named_pipe::tests::child_peer",
                "--ignored",
                "--nocapture",
            ])
            .env("RIME_TEST_PIPE", &name)
            .env("RIME_TEST_PARENT", std::process::id().to_string())
            .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        struct ChildGuard<'a>(&'a mut std::process::Child);
        impl Drop for ChildGuard<'_> {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let guard = ChildGuard(&mut child);
        host.expect_process(guard.0.id());
        host.publish_model(UiModel {
            revision: 123,
            application: Some(crate::protocol::application::ApplicationInfo {
                executable: "editor.exe".into(),
            }),
            ..UiModel::default()
        })
        .unwrap();
        host.reload_config().unwrap();
        let mut intent = None;
        wait_until(|| {
            intent = host.try_intent().unwrap();
            intent.is_some()
        });
        assert_eq!(
            intent.unwrap(),
            UiIntent {
                revision: 123,
                action: UiAction::SelectCandidate(2)
            }
        );
        let mut presentation = None;
        wait_until(|| {
            presentation = host.try_presentation().unwrap();
            presentation.is_some()
        });
        assert_eq!(
            presentation.unwrap(),
            UiPresentation {
                revision: 123,
                navigation: crate::protocol::view::NavigationMap([
                    crate::protocol::view::NavigationKey::Down,
                    crate::protocol::view::NavigationKey::Up,
                    crate::protocol::view::NavigationKey::Left,
                    crate::protocol::view::NavigationKey::Right,
                ]),
            }
        );
        host.shutdown();
        let mut status = None;
        wait_until(|| {
            status = guard.0.try_wait().unwrap();
            status.is_some()
        });
        assert!(status.unwrap().success());
    }

    #[test]
    #[ignore = "subprocess fixture for named_pipe_roundtrip_across_processes"]
    fn child_peer() {
        let name = std::env::var("RIME_TEST_PIPE").unwrap();
        let parent = std::env::var("RIME_TEST_PARENT").unwrap().parse().unwrap();
        let mut view = PipeViewPort::connect(name, parent, 0, 0).unwrap();
        let mut model = None;
        wait_until(|| {
            model = view.try_model().unwrap();
            model.is_some()
        });
        let model = model.unwrap();
        assert_eq!(model.revision, 123);
        assert_eq!(model.application.unwrap().executable, "editor.exe");
        wait_until(|| view.take_config_reload().unwrap());
        let mut navigation = crate::protocol::view::NavigationMap::default();
        navigation.0.swap(0, 1);
        view.publish_presentation(UiPresentation {
            revision: model.revision,
            navigation,
        })
        .unwrap();
        view.send_intent(UiIntent {
            revision: model.revision,
            action: crate::protocol::view::UiAction::SelectCandidate(2),
        })
        .unwrap();
        wait_until(|| view.try_model().is_err());
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "IPC operation timed out"
            );
            thread::park_timeout(Duration::from_millis(2));
        }
    }

    fn pair() -> (PipeHostPort, PipeViewPort) {
        use std::sync::atomic::AtomicU64;
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            r"\\.\pipe\rime.toy.test.{}.{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        );
        let host = PipeHostPort::create(&name, 0, 0).unwrap();
        host.expect_process(std::process::id());
        let view = PipeViewPort::connect(name, std::process::id(), 0, 0).unwrap();
        (host, view)
    }

    #[test]
    fn named_pipe_exchanges_large_models_and_intents_then_shuts_down() {
        use crate::protocol::view::UiAction;
        let (mut host, mut view) = pair();
        let mut model = UiModel {
            revision: 42,
            ..UiModel::default()
        };
        model.schema_icons.chinese = Some(r"C:\Rime\icons\中.ico".into());
        model.schema_icons.generation = 1;
        model.context.auxiliary = crate::Text::new("全寬文字");
        model.context.auxiliary_kind = Some(crate::protocol::model::AuxiliaryKind::FullShape);
        // Exceeds the pipe buffer to exercise overlapped writes.
        model.context.preedit = crate::protocol::model::Text::new("字".repeat(100_000));
        host.publish_model(model.clone()).unwrap();
        let mut received = None;
        wait_until(|| {
            received = view.try_model().unwrap();
            received.is_some()
        });
        assert_eq!(received.unwrap(), model);
        host.reload_config().unwrap();
        wait_until(|| view.take_config_reload().unwrap());
        assert!(!view.take_config_reload().unwrap());
        // No new model revision is needed to deliver a control signal.
        assert_eq!(view.try_model().unwrap(), None);
        let intent = UiIntent {
            revision: 42,
            action: UiAction::SelectCandidate(3),
        };
        view.send_intent(intent.clone()).unwrap();
        let mut received = None;
        wait_until(|| {
            received = host.try_intent().unwrap();
            received.is_some()
        });
        assert_eq!(received.unwrap(), intent);
        host.shutdown();
        wait_until(|| view.try_model().is_err());
    }

    #[test]
    fn ui_can_connect_before_engine_publishes_its_first_model() {
        use crate::protocol::view::UiAction;
        let (mut host, mut view) = pair();
        // 双向传输可用时，引擎仍未产生任何 model。
        let intent = UiIntent {
            revision: 0,
            action: UiAction::SelectCandidate(0),
        };
        view.send_intent(intent.clone()).unwrap();
        let mut received = None;
        wait_until(|| {
            received = host.try_intent().unwrap();
            received.is_some()
        });
        assert_eq!(received.unwrap(), intent);
        assert_eq!(view.try_model().unwrap(), None);

        let model = UiModel {
            revision: 1,
            ..Default::default()
        };
        host.publish_model(model.clone()).unwrap();
        let mut received = None;
        wait_until(|| {
            received = view.try_model().unwrap();
            received.is_some()
        });
        assert_eq!(received.unwrap(), model);
        host.shutdown();
        wait_until(|| view.try_model().is_err());
    }

    #[test]
    fn pipe_disconnect_and_unconnected_worker_drop_are_bounded() {
        let (mut host, mut view) = pair();
        host.publish_model(UiModel::default()).unwrap();
        wait_until(|| view.try_model().unwrap().is_some());
        drop(host);
        wait_until(|| view.try_model().is_err());
        let name = format!(r"\\.\pipe\rime.toy.unconnected.{}", std::process::id());
        let start = std::time::Instant::now();
        drop(PipeHostPort::create(&name, 0, 0).unwrap());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn frames_handle_fragmentation_and_invalid_lengths() {
        let mut bytes = Vec::new();
        protocol::encode(
            &protocol::frame(Payload::Model(Box::default()), 1).unwrap(),
            &mut bytes,
        )
        .unwrap();
        let mut decoder = Decoder::default();
        for byte in &bytes[..bytes.len() - 1] {
            decoder.push(&[*byte]).unwrap();
            assert!(decoder.next().unwrap().is_none());
        }
        decoder.push(&[*bytes.last().unwrap()]).unwrap();
        assert!(matches!(
            decoder.next().unwrap().unwrap().body,
            Some(Body::Snapshot(_))
        ));
        decoder
            .push(&((protocol::MAX_FRAME + 1) as u32).to_le_bytes())
            .unwrap();
        assert!(decoder.next().is_err());
        assert!(
            protocol::established(
                wire::Frame {
                    protocol_version: 99,
                    connection_epoch: 1,
                    body: Some(Body::Shutdown(wire::Empty {}))
                },
                1,
                false
            )
            .is_err()
        );
    }
}
