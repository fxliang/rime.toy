//! Process-wide DPI setup, called before either process creates windows.
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::HiDpi::*;
use windows::core::{BOOL, Result, s, w};

// A manifest or a previous call can already have fixed process awareness.
// In that case Windows refuses further changes, and we must leave it alone.
fn initialize_with(
    mut context: impl FnMut(DPI_AWARENESS_CONTEXT) -> Option<Result<()>>,
    mut per_monitor: impl FnMut() -> Result<()>,
) -> Result<()> {
    for awareness in [
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
    ] {
        match context(awareness) {
            Some(Ok(())) => return Ok(()),
            Some(Err(error)) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => return Ok(()),
            _ => {}
        }
    }
    match per_monitor() {
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(()),
        result => result,
    }
}

pub(crate) fn initialize() -> Result<()> {
    // SetProcessDpiAwarenessContext is absent on Windows 10 1507/1511.
    // Do not import it statically: the loader runs before our version checks.
    type SetContext = unsafe extern "system" fn(DPI_AWARENESS_CONTEXT) -> BOOL;
    let set_context = unsafe {
        GetModuleHandleW(w!("user32.dll"))
            .ok()
            .and_then(|module| GetProcAddress(module, s!("SetProcessDpiAwarenessContext")))
            .map(|procedure| {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, SetContext>(procedure)
            })
    };
    initialize_with(
        |context| set_context.map(|set| unsafe { set(context).ok() }),
        || unsafe { SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE) },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
    use windows::core::Error;

    #[test]
    fn dpi_uses_v2_v1_or_shcore_and_preserves_existing_awareness() {
        for accepted in [Some(0), Some(1), Some(2), None] {
            let mut attempts = 0;
            let mut fallback = false;
            initialize_with(
                |context| {
                    assert_eq!(
                        context,
                        [
                            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE
                        ][attempts]
                    );
                    let index = attempts;
                    attempts += 1;
                    accepted.map(|accepted| {
                        if accepted == index {
                            Ok(())
                        } else {
                            Err(Error::from_hresult(ERROR_INVALID_PARAMETER.to_hresult()))
                        }
                    })
                },
                || {
                    fallback = true;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(attempts, accepted.map_or(2, |index| (index + 1).min(2)));
            assert_eq!(fallback, accepted.is_none_or(|index| index >= 2));
        }
        let mut attempts = 0;
        initialize_with(
            |_| {
                attempts += 1;
                Some(Err(Error::from_hresult(ERROR_ACCESS_DENIED.to_hresult())))
            },
            || panic!("manifest already set awareness"),
        )
        .unwrap();
        assert_eq!(attempts, 1);
        assert!(
            initialize_with(
                |_| None,
                || Err(Error::from_hresult(ERROR_INVALID_PARAMETER.to_hresult()))
            )
            .is_err()
        );
    }
}
