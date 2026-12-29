//! Data-only boundary between the application host and a candidate UI.
//! Both endpoints are nonblocking; an IPC adapter must arrange its own wakeups.

use super::model::UiModel;
use serde::{Deserialize, Serialize};

/// Engine navigation directions, independent of renderer styles and key codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationKey {
    Up,
    Down,
    Left,
    Right,
}

impl NavigationKey {
    pub fn from_keysym(keysym: u32) -> Option<Self> {
        match keysym {
            0xff52 => Some(Self::Up),
            0xff54 => Some(Self::Down),
            0xff51 => Some(Self::Left),
            0xff53 => Some(Self::Right),
            _ => None,
        }
    }
    pub fn keysym(self) -> u32 {
        match self {
            Self::Up => 0xff52,
            Self::Down => 0xff54,
            Self::Left => 0xff51,
            Self::Right => 0xff53,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::Left => 2,
            Self::Right => 3,
        }
    }
}

/// Screen direction → engine direction for the successfully presented surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationMap(pub [NavigationKey; 4]);

impl Default for NavigationMap {
    fn default() -> Self {
        use NavigationKey::*;
        Self([Up, Down, Left, Right])
    }
}

impl NavigationMap {
    pub fn map(self, key: NavigationKey) -> NavigationKey {
        self.0[key.index()]
    }
    pub fn is_valid(self) -> bool {
        self.0
            .iter()
            .fold(0u8, |mask, key| mask | (1 << key.index()))
            == 0b1111
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPresentation {
    pub revision: u64,
    pub navigation: NavigationMap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiAction {
    HighlightCandidate(usize),
    SelectCandidate(usize),
    ScrollCandidates { down: bool },
    MoveCandidate { down: bool },
}

/// Revision of the presented model protects against actions on an old page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiIntent {
    pub revision: u64,
    pub action: UiAction,
}

/// Requests on the UI control plane. Backend-specific fields remain opaque to
/// the host, but use a typed Protobuf Struct on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiControlRequest {
    pub request_id: u64,
    pub action: String,
    pub backend: String,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiControlResponse {
    pub request_id: u64,
    pub success: bool,
    pub backend: String,
    pub error: Option<String>,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

/// Backend catalog item reported by the UI; contains no implementation details.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendEntry {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiLinkError {
    pub message: String,
}

impl std::fmt::Display for UiLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UiLinkError {}

pub trait HostUiPort {
    /// Latest presentation feedback coalesces independently of action FIFO.
    fn try_presentation(&mut self) -> Result<Option<UiPresentation>, UiLinkError> {
        Ok(None)
    }
    /// Coalesced control signal, independent of model/action revisions.
    fn reload_config(&mut self) -> Result<(), UiLinkError> {
        Err(UiLinkError {
            message: "UI config reload unsupported".into(),
        })
    }
    fn send_control(&mut self, _request: UiControlRequest) -> Result<(), UiLinkError> {
        Err(UiLinkError {
            message: "UI control plane unsupported".into(),
        })
    }
    fn try_control_response(&mut self) -> Result<Option<UiControlResponse>, UiLinkError> {
        Ok(None)
    }
    fn publish_model(&mut self, model: UiModel) -> Result<(), UiLinkError>;
    fn try_intent(&mut self) -> Result<Option<UiIntent>, UiLinkError>;
}

pub trait ViewHostPort {
    fn publish_presentation(&mut self, _presentation: UiPresentation) -> Result<(), UiLinkError> {
        Ok(())
    }
    fn take_config_reload(&mut self) -> Result<bool, UiLinkError> {
        Ok(false)
    }
    fn try_control_request(&mut self) -> Result<Option<UiControlRequest>, UiLinkError> {
        Ok(None)
    }
    fn send_control_response(&mut self, _response: UiControlResponse) -> Result<(), UiLinkError> {
        Err(UiLinkError {
            message: "UI control plane unsupported".into(),
        })
    }
    fn try_model(&mut self) -> Result<Option<UiModel>, UiLinkError>;
    fn send_intent(&mut self, intent: UiIntent) -> Result<(), UiLinkError>;
}
