//! Runtime OS requirements of the renderers selected by UI backends.
//!
//! Requirements are checked before a backend creates native windows or
//! graphics resources, both on startup and when switching the active backend.

/// Built-in UI backend identifiers. Keep this order stable for menus and
/// control-plane responses.
pub const BACKENDS: [&str; 4] = ["legacy", "win10", "abc", "eleven"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OsVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl OsVersion {
    pub const fn new(major: u32, minor: u32, build: u32) -> Self {
        Self {
            major,
            minor,
            build,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub component: &'static str,
    pub minimum: OsVersion,
    /// Human-readable release name corresponding to `minimum`.
    pub release: &'static str,
    /// Feature that motivates the minimum version.
    pub reason: &'static str,
}

impl Requirement {
    pub fn satisfied_by(self, version: OsVersion) -> bool {
        version >= self.minimum
    }

    pub fn describe(self, version: OsVersion) -> String {
        format!(
            "{} requires {} (build {}) or later for {}; current Windows version is {}.{}.{} (build {})",
            self.component,
            self.release,
            self.minimum.build,
            self.reason,
            version.major,
            version.minor,
            version.build,
            version.build,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    DirectComposition,
    HwndDirect2D,
    XamlIsland,
}

impl Renderer {
    pub const ALL: [Self; 3] = [
        Self::DirectComposition,
        Self::HwndDirect2D,
        Self::XamlIsland,
    ];

    /// The native renderer sets the Windows floor, independently of guest IDs.
    /// DPI setup falls back to Per-Monitor V1.
    pub const fn requirement(self) -> Requirement {
        match self {
            Self::DirectComposition => Requirement {
                component: "DirectComposition renderer",
                minimum: OsVersion::new(10, 0, 10240),
                release: "Windows 10 1507",
                reason: "Rust Windows target baseline, DirectComposition and DirectWrite 3 fonts",
            },
            Self::HwndDirect2D => Requirement {
                component: "HWND Direct2D renderer",
                minimum: OsVersion::new(10, 0, 10240),
                release: "Windows 10 1507",
                reason: "Rust Windows target baseline and DirectWrite 3 fonts",
            },
            Self::XamlIsland => Requirement {
                component: "XAML Island renderer",
                minimum: OsVersion::new(10, 0, 18362),
                release: "Windows 10 1903",
                reason: "DirectComposition-backed WinRT XAML Island hosting",
            },
        }
    }
}

pub fn requirement(backend: &str) -> Option<Requirement> {
    let (id, renderer) = match backend {
        "legacy" => ("legacy", Renderer::DirectComposition),
        "win10" => ("win10", Renderer::HwndDirect2D),
        "abc" => ("abc", Renderer::HwndDirect2D),
        "eleven" => ("eleven", Renderer::XamlIsland),
        _ => return None,
    };
    Some(Requirement {
        component: id,
        ..renderer.requirement()
    })
}

pub fn check_at(backend: &str, version: OsVersion) -> Result<(), String> {
    match requirement(backend) {
        Some(requirement) if !requirement.satisfied_by(version) => {
            Err(requirement.describe(version))
        }
        Some(_) => Ok(()),
        None => Err(format!("unsupported UI backend: {backend}")),
    }
}

/// Query the real OS version through `RtlGetVersion`, which is not affected by
/// executable compatibility manifests.
#[cfg(windows)]
pub fn current() -> OsVersion {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    type RtlGetVersion = unsafe extern "system" fn(*mut OsVersionInfoW) -> i32;

    unsafe {
        let Ok(module) =
            windows::Win32::System::LibraryLoader::GetModuleHandleW(windows::core::w!("ntdll.dll"))
        else {
            return OsVersion::new(0, 0, 0);
        };
        let procedure = windows::Win32::System::LibraryLoader::GetProcAddress(
            module,
            windows::core::PCSTR(b"RtlGetVersion\0".as_ptr()),
        );
        let Some(procedure) = procedure else {
            return OsVersion::new(0, 0, 0);
        };
        let function: RtlGetVersion = std::mem::transmute(procedure);
        let mut info = OsVersionInfoW {
            size: std::mem::size_of::<OsVersionInfoW>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        if function(&mut info) >= 0 {
            OsVersion::new(info.major, info.minor, info.build)
        } else {
            OsVersion::new(0, 0, 0)
        }
    }
}

#[cfg(windows)]
pub fn check(backend: &str) -> Result<(), String> {
    check_at(backend, current())
}

pub fn check_renderer_at(renderer: Renderer, version: OsVersion) -> Result<(), String> {
    let requirement = renderer.requirement();
    if requirement.satisfied_by(version) {
        Ok(())
    } else {
        Err(requirement.describe(version))
    }
}

pub fn check_renderer(renderer: Renderer) -> Result<(), String> {
    check_renderer_at(renderer, current())
}

#[cfg(windows)]
pub fn backend_requirement_list() -> serde_json::Value {
    serde_json::json!(
        BACKENDS
            .into_iter()
            .filter_map(requirement)
            .map(|requirement| serde_json::json!({
                "backend": requirement.component,
                "minimum_version": format!(
                    "{}.{}.{}",
                    requirement.minimum.major,
                    requirement.minimum.minor,
                    requirement.minimum.build
                ),
                "minimum_build": requirement.minimum.build,
                "release": requirement.release,
                "reason": requirement.reason,
            }))
            .collect::<Vec<_>>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_backend_declares_a_version_requirement_and_reports_unsupported_systems() {
        for backend in BACKENDS {
            assert!(requirement(backend).is_some(), "{backend}");
        }
        let old = OsVersion::new(6, 3, 9600);
        for backend in ["legacy", "win10", "abc", "eleven"] {
            assert!(check_at(backend, old).is_err(), "{backend}");
        }
        for backend in ["legacy", "win10", "abc"] {
            assert!(check_at(backend, OsVersion::new(10, 0, 10239)).is_err());
            for build in [10240, 10586, 14393, 15063, 19045] {
                assert!(check_at(backend, OsVersion::new(10, 0, build)).is_ok());
            }
        }
        assert!(check_at("eleven", OsVersion::new(10, 0, 17763)).is_err());
        assert!(check_at("eleven", OsVersion::new(10, 0, 18362)).is_ok());
        assert!(check_at("eleven", OsVersion::new(10, 0, 19045)).is_ok());
        assert!(check_at("eleven", OsVersion::new(10, 0, 22000)).is_ok());
        assert!(check_at("eleven", OsVersion::new(11, 0, 26100)).is_ok());
        let error = check_at("eleven", OsVersion::new(10, 0, 17763)).unwrap_err();
        assert!(error.contains("Windows 10 1903"));
        assert!(error.contains("18362"));
        assert!(error.contains("17763"));
        assert!(check_at("unknown", old).is_err());
    }

    #[test]
    fn renderer_requirements_do_not_depend_on_backend_names() {
        let old = OsVersion::new(10, 0, 10239);
        let baseline = OsVersion::new(10, 0, 10240);
        for renderer in Renderer::ALL {
            assert!(check_renderer_at(renderer, old).is_err());
        }
        assert!(check_renderer_at(Renderer::HwndDirect2D, baseline).is_ok());
        assert!(check_renderer_at(Renderer::DirectComposition, baseline).is_ok());
        assert!(check_renderer_at(Renderer::XamlIsland, baseline).is_err());
        assert!(check_renderer_at(Renderer::XamlIsland, OsVersion::new(10, 0, 18362)).is_ok());
        let error = check_renderer_at(Renderer::HwndDirect2D, old).unwrap_err();
        assert!(error.contains("HWND Direct2D renderer"));
        assert!(!error.contains("win10"));
    }
}
