//! Bounded JSON framing over local named pipes. All I/O runs on a worker.
//! Host/view methods only access mailboxes, never wait for the peer.

use crate::protocol::model::UiModel;
use crate::protocol::view::{HostUiPort, UiIntent, UiLinkError, UiPresentation, ViewHostPort};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
use windows::core::PCWSTR;

const VERSION: u32 = 6;
const MAX_FRAME: usize = 2 * 1024 * 1024;
const MAX_INTENTS: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
enum Payload {
    Presentation(UiPresentation),
    ReloadConfig,
    Model(Box<UiModel>),
    Intent(UiIntent),
    Shutdown,
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    version: u32,
    payload: Payload,
}

fn encode(payload: Payload) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(&Envelope {
        version: VERSION,
        payload,
    })?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame too large",
        ));
    }
    let mut framed = (bytes.len() as u32).to_le_bytes().to_vec();
    framed.extend(bytes);
    Ok(framed)
}

#[derive(Default)]
struct Decoder(Vec<u8>);
impl Decoder {
    fn next(&mut self) -> io::Result<Option<Payload>> {
        if self.0.len() < 4 {
            return Ok(None);
        }
        let size = u32::from_le_bytes(self.0[..4].try_into().unwrap()) as usize;
        if size == 0 || size > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid IPC length",
            ));
        }
        if self.0.len() < size + 4 {
            return Ok(None);
        }
        let envelope: Envelope = serde_json::from_slice(&self.0[4..size + 4])?;
        self.0.drain(..size + 4);
        if envelope.version != VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC version mismatch",
            ));
        }
        Ok(Some(envelope.payload))
    }
}

#[derive(Default)]
struct Mailbox {
    presentation: Option<UiPresentation>,
    reload_config: bool,
    model: Option<UiModel>,
    intents: VecDeque<UiIntent>,
}

struct Shared {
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
        if let Some(join) = &self.join {
            join.thread().unpark();
        }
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

fn shared(thread: u32, message: u32, peer: u32) -> Arc<Shared> {
    Arc::new(Shared {
        mailbox: Mutex::new(Mailbox::default()),
        stop: AtomicBool::new(false),
        disconnected: AtomicBool::new(false),
        shutdown: AtomicBool::new(false),
        expected_peer: AtomicU32::new(peer),
        wake_thread: thread,
        wake_message: message,
    })
}

impl PipeHostPort {
    pub fn create(name: &str, thread: u32, message: u32) -> io::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                None,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let pipe = unsafe { File::from_raw_handle(handle.0) };
        let shared = shared(thread, message, 0);
        let state = shared.clone();
        let join = thread::Builder::new()
            .name("ui-pipe-host".into())
            .spawn(move || {
                server(pipe, &state);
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
        let shared = shared(thread, message, parent);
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

fn raw(pipe: &File) -> HANDLE {
    HANDLE(pipe.as_raw_handle())
}

fn server(pipe: File, shared: &Shared) {
    let mut connection_wait = Some(crate::startup::span("ipc.host.wait_for_ui"));
    while !shared.stop.load(Ordering::Acquire) {
        if shared.expected_peer.load(Ordering::Acquire) == 0 {
            thread::park_timeout(Duration::from_millis(8));
            continue;
        }
        let result = unsafe { ConnectNamedPipe(raw(&pipe), None) };
        let connected = result.is_ok()
            || result
                .as_ref()
                .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult());
        if connected {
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
        } else if result.as_ref().is_err_and(|e| {
            e.code() != ERROR_PIPE_LISTENING.to_hresult() && e.code() != ERROR_NO_DATA.to_hresult()
        }) {
            break;
        }
        thread::park_timeout(Duration::from_millis(8));
    }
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
                FILE_ATTRIBUTE_NORMAL,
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
        thread::park_timeout(Duration::from_millis(8));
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
    unsafe {
        SetNamedPipeHandleState(raw(&pipe), Some(&PIPE_NOWAIT), None, None)?;
    }
    drop(connection_wait);
    crate::startup::event(format_args!("IPC UI CONNECTED host_pid={pid}"));
    exchange(&pipe, shared, false)
}

fn exchange(pipe: &File, shared: &Shared, host: bool) -> io::Result<()> {
    let mut decoder = Decoder::default();
    let mut pending = Vec::new();
    let mut offset = 0;
    let mut last_revision = None;
    let mut first_model_received = false;
    let mut closing = false;
    let mut close_deadline = None;
    while !shared.stop.load(Ordering::Acquire) {
        if offset == pending.len() {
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
                        .model
                        .as_ref()
                        .filter(|m| Some(m.revision) != last_revision)
                        .map(|m| {
                            last_revision = Some(m.revision);
                            Payload::Model(Box::new(m.clone()))
                        })
                } else {
                    mailbox
                        .presentation
                        .take()
                        .map(Payload::Presentation)
                        .or_else(|| mailbox.intents.pop_front().map(Payload::Intent))
                }
            };
            pending = match payload {
                Some(p) => encode(p)?,
                None => Vec::new(),
            };
            offset = 0;
        }
        if offset < pending.len() {
            let mut written = 0;
            unsafe {
                WriteFile(
                    raw(pipe),
                    Some(&pending[offset..pending.len().min(offset + 8192)]),
                    Some(&mut written),
                    None,
                )?;
            }
            offset += written as usize;
            if closing && offset == pending.len() {
                // DisconnectNamedPipe discards unread bytes. Give the peer
                // time to read Shutdown and close its end before disconnecting.
                close_deadline
                    .get_or_insert_with(|| std::time::Instant::now() + Duration::from_millis(500));
            }
        }
        if close_deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
            return Ok(());
        }
        let mut bytes = [0u8; 8192];
        let mut count = 0;
        let result = unsafe { ReadFile(raw(pipe), Some(&mut bytes), Some(&mut count), None) };
        if let Err(error) = result {
            if error.code() != ERROR_NO_DATA.to_hresult() {
                return Err(error.into());
            }
        } else if count == 0 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "IPC peer closed"));
        } else {
            decoder.0.extend_from_slice(&bytes[..count as usize]);
            while let Some(payload) = decoder.next()? {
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
                    Payload::ReloadConfig if !host => mailbox.reload_config = true,
                    Payload::Model(model) if !host => {
                        if !first_model_received {
                            first_model_received = true;
                            crate::startup::event(format_args!(
                                "IPC UI FIRST MODEL RECEIVED revision={}",
                                model.revision
                            ));
                        }
                        mailbox.model = Some(*model);
                    }
                    Payload::Intent(intent) if host && mailbox.intents.len() < MAX_INTENTS => {
                        mailbox.intents.push_back(intent)
                    }
                    Payload::Shutdown if !host => return Ok(()),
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
        }
        thread::park_timeout(Duration::from_millis(8));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_pipe_roundtrip_across_processes() {
        use crate::protocol::view::UiAction;
        use std::os::windows::process::CommandExt;
        let name = format!(r"\\.\pipe\rime.toy.process-test.{}", std::process::id());
        let mut host = PipeHostPort::create(&name, 0, 0).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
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
        // Exceeds the pipe buffer to exercise partial nonblocking writes.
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
        let bytes = encode(Payload::Model(Box::default())).unwrap();
        let mut decoder = Decoder::default();
        for byte in &bytes[..bytes.len() - 1] {
            decoder.0.push(*byte);
            assert!(decoder.next().unwrap().is_none());
        }
        decoder.0.push(*bytes.last().unwrap());
        assert!(matches!(decoder.next().unwrap(), Some(Payload::Model(_))));
        decoder.0 = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
        assert!(decoder.next().is_err());
        let bytes = serde_json::to_vec(&Envelope {
            version: 99,
            payload: Payload::Shutdown,
        })
        .unwrap();
        decoder.0 = (bytes.len() as u32).to_le_bytes().to_vec();
        decoder.0.extend(bytes);
        assert!(decoder.next().is_err());
    }
}
