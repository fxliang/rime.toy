//! Each operation owns a stable OVERLAPPED and buffer until completion, including
//! cancellation. One worker may keep a read and write outstanding simultaneously.
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle},
};
use windows::Win32::{
    Foundation::*,
    Storage::FileSystem::{ReadFile, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::ConnectNamedPipe,
        Threading::{CreateEventW, ResetEvent, SetEvent},
    },
};

pub(super) fn raw(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}
pub(super) fn win_io(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xffff)
}
pub(super) struct Event(File);
impl Event {
    pub fn new(manual: bool) -> io::Result<Self> {
        let handle = unsafe { CreateEventW(None, manual, false, None) }.map_err(win_io)?;
        Ok(Self(unsafe { File::from_raw_handle(handle.0) }))
    }
    pub fn handle(&self) -> HANDLE {
        raw(&self.0)
    }
    pub fn signal(&self) {
        let _ = unsafe { SetEvent(self.handle()) };
    }
}
pub(super) struct Operation<'a> {
    pipe: &'a File,
    event: Event,
    state: Box<OVERLAPPED>,
    buffer: Vec<u8>,
    active: bool,
}
impl<'a> Operation<'a> {
    pub fn new(pipe: &'a File) -> io::Result<Self> {
        let event = Event::new(true)?;
        let state = Box::new(OVERLAPPED {
            hEvent: event.handle(),
            ..Default::default()
        });
        Ok(Self {
            pipe,
            event,
            state,
            buffer: Vec::new(),
            active: false,
        })
    }
    pub fn event(&self) -> HANDLE {
        self.event.handle()
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn len(&self) -> usize {
        self.buffer.len()
    }
    pub fn data(&self) -> &[u8] {
        assert!(
            !self.active,
            "read buffer is owned by an active I/O operation"
        );
        &self.buffer
    }
    pub fn buffer_mut(&mut self) -> &mut Vec<u8> {
        assert!(!self.active, "buffer is owned by an active I/O operation");
        &mut self.buffer
    }
    fn prepare(&mut self) -> io::Result<()> {
        assert!(!self.active);
        unsafe { ResetEvent(self.event()) }.map_err(win_io)?;
        *self.state = OVERLAPPED {
            hEvent: self.event(),
            ..Default::default()
        };
        self.active = true;
        Ok(())
    }
    fn started(&mut self, status: windows::core::Result<()>) -> io::Result<()> {
        if let Err(e) = status {
            if e.code() != ERROR_IO_PENDING.to_hresult() {
                self.active = false;
                return Err(win_io(e));
            }
        }
        Ok(())
    }
    pub fn connect(&mut self) -> io::Result<()> {
        self.prepare()?;
        let status = unsafe { ConnectNamedPipe(raw(self.pipe), Some(&mut *self.state)) };
        if status
            .as_ref()
            .is_err_and(|e| e.code() == ERROR_PIPE_CONNECTED.to_hresult())
        {
            self.active = false;
            return Ok(());
        }
        self.started(status)
    }
    pub fn read(&mut self) -> io::Result<()> {
        assert!(!self.active);
        self.buffer.resize(8192, 0);
        self.prepare()?;
        let status = unsafe {
            ReadFile(
                raw(self.pipe),
                Some(&mut self.buffer),
                None,
                Some(&mut *self.state),
            )
        };
        self.started(status)
    }
    pub fn write(&mut self, offset: usize) -> io::Result<()> {
        self.prepare()?;
        let status = unsafe {
            WriteFile(
                raw(self.pipe),
                Some(&self.buffer[offset..]),
                None,
                Some(&mut *self.state),
            )
        };
        self.started(status)
    }
    pub fn poll(&mut self) -> io::Result<Option<usize>> {
        if !self.active {
            return Ok(None);
        }
        let mut count = 0;
        match unsafe { GetOverlappedResult(raw(self.pipe), &*self.state, &mut count, false) } {
            Ok(()) => {
                self.active = false;
                Ok(Some(count as usize))
            }
            Err(e) if e.code() == ERROR_IO_INCOMPLETE.to_hresult() => Ok(None),
            Err(e) => {
                self.active = false;
                Err(win_io(e))
            }
        }
    }
}
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        if self.active {
            // Never free a buffer/OVERLAPPED still owned by the kernel. Cancel
            // only this operation, then reap its completion before dropping.
            let _ = unsafe { CancelIoEx(raw(self.pipe), Some(&*self.state)) };
            let mut transferred = 0;
            let _ = unsafe {
                GetOverlappedResult(raw(self.pipe), &*self.state, &mut transferred, true)
            };
        }
    }
}
