//! Opt-in in-process caret probe, assembled at build time from the original code.
//! Called only on the caret worker. Uncertain timeout allocations stay alive.
use crate::protocol::model::Rect;
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Debug::{
    FlushInstructionCache, ReadProcessMemory, WriteProcessMemory,
};
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{s, w};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
struct Allocation {
    process: Handle,
    address: *mut c_void,
    thread: Option<Handle>,
}
impl Allocation {
    fn can_release(&self) -> bool {
        if unsafe { WaitForSingleObject(self.process.0, 0) } == WAIT_OBJECT_0 {
            return true; // The target has already reclaimed its address space.
        }
        let Some(thread) = &self.thread else {
            return true;
        };
        if unsafe { WaitForSingleObject(thread.0, 0) } != WAIT_OBJECT_0 {
            return false;
        }
        let mut exit = 0;
        // Exit 3 means SendMessageTimeout failed. Even though the remote thread
        // finished, its UI-thread hook may still be inside a COM provider.
        // Never free that page until target exit; allow at most one pending page.
        unsafe { GetExitCodeThread(thread.0, &mut exit) }.is_ok() && matches!(exit, 0 | 1 | 2 | 4)
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        if self.can_release() {
            let _ = unsafe { VirtualFreeEx(self.process.0, self.address, 0, MEM_RELEASE) };
        }
        // An uncertain/running allocation is reclaimed by the target on exit.
    }
}

#[derive(Default)]
pub(super) struct Probe {
    pending: Option<Allocation>,
}

fn payload(x64: bool) -> Option<(&'static [u8], usize, usize)> {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        Some(if x64 {
            (
                include_bytes!(concat!(env!("OUT_DIR"), "/caret-hook-64.bin")),
                0x4e0,
                56,
            )
        } else {
            (
                include_bytes!(concat!(env!("OUT_DIR"), "/caret-hook-32.bin")),
                0x43c,
                32,
            )
        })
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = x64;
        None // No ARM64 probe; keep ordinary positioning fallback.
    }
}

impl Probe {
    pub fn query(&mut self, hwnd: HWND) -> Option<Rect> {
        if let Some(pending) = &self.pending {
            if !pending.can_release() {
                return None;
            }
            self.pending = None;
        }
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return None;
        }
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || tid == 0 || pid == std::process::id() {
            return None;
        }
        // Some applications refresh their caret only after this notification.
        let _ = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_IME_COMPOSITION,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                30,
                None,
            )
        };
        let process = Handle(
            unsafe {
                OpenProcess(
                    PROCESS_CREATE_THREAD
                        | PROCESS_QUERY_INFORMATION
                        | PROCESS_VM_OPERATION
                        | PROCESS_VM_WRITE
                        | PROCESS_VM_READ
                        | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            }
            .ok()?,
        );
        // Optional probing must not prevent the host from loading on old Win10.
        // Without the newer architecture API, use ordinary caret positioning.
        type QueryMachine =
            unsafe extern "system" fn(HANDLE, *mut u16, *mut u16) -> windows::core::BOOL;
        let query = unsafe {
            let module =
                windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("kernel32.dll")).ok()?;
            let procedure = windows::Win32::System::LibraryLoader::GetProcAddress(
                module,
                s!("IsWow64Process2"),
            )?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryMachine>(procedure)
        };
        let mut machine = 0;
        let mut native = 0;
        unsafe { query(process.0, &mut machine, &mut native) }
            .ok()
            .ok()?;
        let x64 = match (machine, native) {
            (0, 0x8664) => true,
            (0x014c, 0x8664) | (0, 0x014c) => false,
            _ => return None, // ARM/ARM64EC and emulated ARM-host cases stay on fallback.
        };
        let (bytes, entry, rect_offset) = payload(x64)?;
        let mut code = bytes.to_vec();
        let mut modules = [HMODULE::default(); 512];
        let mut needed = 0;
        unsafe {
            K32EnumProcessModulesEx(
                process.0,
                modules.as_mut_ptr(),
                size_of_val(&modules) as u32,
                &mut needed,
                LIST_MODULES_ALL.0,
            )
        }
        .ok()
        .ok()?;
        let (mut user32, mut combase) = (None, None);
        for module in modules
            .iter()
            .take((needed as usize / size_of::<HMODULE>()).min(modules.len()))
        {
            let mut name = [0u16; 256];
            let count = unsafe { K32GetModuleBaseNameW(process.0, Some(*module), &mut name) };
            match String::from_utf16_lossy(&name[..count as usize])
                .to_ascii_lowercase()
                .as_str()
            {
                "user32.dll" => user32 = Some(module.0 as usize),
                "combase.dll" => combase = Some(module.0 as usize),
                _ => {}
            }
        }
        let (user32, combase) = (user32?, combase?);
        let message = unsafe { RegisterWindowMessageW(w!("WM_GET_CARET_POS")) };
        if message == 0 {
            return None;
        }
        if x64 {
            code[0..8].copy_from_slice(&(user32 as u64).to_le_bytes());
            code[8..16].copy_from_slice(&(combase as u64).to_le_bytes());
            code[16..24].copy_from_slice(&(hwnd.0 as u64).to_le_bytes());
            code[24..28].copy_from_slice(&tid.to_le_bytes());
            code[28..32].copy_from_slice(&message.to_le_bytes());
        } else {
            for (offset, value) in [
                (0, user32 as u32),
                (4, combase as u32),
                (8, hwnd.0 as usize as u32),
                (12, tid),
                (16, message),
            ] {
                code[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let address = unsafe {
            VirtualAllocEx(
                process.0,
                None,
                code.len(),
                MEM_RESERVE | MEM_COMMIT,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if address.is_null() {
            return None;
        }
        let mut allocation = Allocation {
            process,
            address,
            thread: None,
        };
        unsafe {
            WriteProcessMemory(
                allocation.process.0,
                address,
                code.as_ptr().cast(),
                code.len(),
                None,
            )
        }
        .ok()?;
        unsafe { FlushInstructionCache(allocation.process.0, Some(address), code.len()) }.ok()?;
        let routine: LPTHREAD_START_ROUTINE = Some(unsafe {
            std::mem::transmute::<*mut c_void, unsafe extern "system" fn(*mut c_void) -> u32>(
                address.byte_add(entry),
            )
        });
        allocation.thread = Some(Handle(
            unsafe {
                CreateRemoteThread(
                    allocation.process.0,
                    None,
                    0,
                    routine,
                    Some(address),
                    0,
                    None,
                )
            }
            .ok()?,
        ));
        let thread = allocation.thread.as_ref().unwrap().0;
        if unsafe { WaitForSingleObject(thread, 150) } != WAIT_OBJECT_0 {
            self.pending = Some(allocation);
            return None;
        }
        let mut exit = 1;
        if unsafe { GetExitCodeThread(thread, &mut exit) }.is_err()
            || !matches!(exit, 0 | 1 | 2 | 4)
        {
            self.pending = Some(allocation);
            return None;
        }
        if exit != 0 {
            return None;
        }
        let mut rect = RECT::default();
        let mut read = 0;
        unsafe {
            ReadProcessMemory(
                allocation.process.0,
                address.byte_add(rect_offset),
                (&mut rect as *mut RECT).cast(),
                size_of::<RECT>(),
                Some(&mut read),
            )
        }
        .ok()?;
        if read != size_of::<RECT>() || rect.bottom <= rect.top || rect.right < rect.left {
            return None;
        }
        physical_rect(hwnd, &mut rect)?;
        Some(Rect {
            x: rect.left as f32,
            y: rect.top as f32,
            width: rect.right.checked_sub(rect.left)?.max(1) as f32,
            height: rect.bottom.checked_sub(rect.top)? as f32,
        })
    }
}

fn physical_rect(hwnd: HWND, rect: &mut RECT) -> Option<()> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::HiDpi::*;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut x = 96;
    let mut y = 96;
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool()
        || unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_err()
    {
        return None;
    }
    type WindowDpi = unsafe extern "system" fn(HWND) -> u32;
    let dpi = unsafe {
        let module =
            windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("user32.dll")).ok()?;
        let procedure =
            windows::Win32::System::LibraryLoader::GetProcAddress(module, s!("GetDpiForWindow"))?;
        let query =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, WindowDpi>(procedure);
        query(hwnd)
    }
    .max(96);
    let scale = x as f64 / dpi as f64;
    let convert = |value: i32, origin: i32| {
        (origin as f64 + (value as f64 - origin as f64) * scale).round() as i32
    };
    rect.left = convert(rect.left, info.rcMonitor.left);
    rect.right = convert(rect.right, info.rcMonitor.left);
    rect.top = convert(rect.top, info.rcMonitor.top);
    rect.bottom = convert(rect.bottom, info.rcMonitor.top);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn finish_with_code(code: *mut c_void) -> u32 {
        code as usize as u32
    }

    #[test]
    fn finished_remote_thread_does_not_imply_finished_ui_hook() {
        // Use this test process's data page and an ordinary local thread.
        // Exit 3 must retain the page even after the thread handle is signalled.
        for (exit, expected_state) in [(0usize, MEM_FREE.0), (3usize, MEM_COMMIT.0)] {
            let process = Handle(
                unsafe {
                    OpenProcess(
                        PROCESS_VM_OPERATION | PROCESS_SYNCHRONIZE,
                        false,
                        std::process::id(),
                    )
                }
                .unwrap(),
            );
            let address = unsafe {
                VirtualAllocEx(
                    process.0,
                    None,
                    4096,
                    MEM_RESERVE | MEM_COMMIT,
                    PAGE_READWRITE,
                )
            };
            assert!(!address.is_null());
            let thread = Handle(
                unsafe {
                    CreateThread(
                        None,
                        0,
                        Some(finish_with_code),
                        Some(exit as *mut c_void),
                        THREAD_CREATION_FLAGS(0),
                        None,
                    )
                }
                .unwrap(),
            );
            assert_eq!(
                unsafe { WaitForSingleObject(thread.0, 5000) },
                WAIT_OBJECT_0
            );
            drop(Allocation {
                process,
                address,
                thread: Some(thread),
            });
            let mut info = MEMORY_BASIC_INFORMATION::default();
            assert_ne!(
                unsafe {
                    VirtualQueryEx(
                        GetCurrentProcess(),
                        Some(address),
                        &mut info,
                        size_of::<MEMORY_BASIC_INFORMATION>(),
                    )
                },
                0
            );
            // Clean up the deliberately retained test page before asserting.
            if info.State.0 == MEM_COMMIT.0 {
                unsafe { VirtualFreeEx(GetCurrentProcess(), address, 0, MEM_RELEASE) }.unwrap();
            }
            assert_eq!(info.State.0, expected_state);
        }
    }
}
