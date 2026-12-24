//! Serializable request/response contract between the host and Rime service.
//!
//! This module has no librime dependency so it can be shared by an in-process
//! adapter or an IPC client/server.

use super::key::KeyEvent;
use super::model::{AuxiliaryKind, InputContext, InputStatus, SchemaIcons};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RimeRequest {
    HighlightCandidate {
        index: usize,
    },
    ProcessKey(KeyEvent),
    SelectCandidate {
        index: usize,
    },
    ScrollCandidates {
        down: bool,
    },
    MoveCandidate {
        down: bool,
    },
    SelectSchema {
        schema_id: String,
    },
    SetOption {
        name: String,
        enabled: bool,
    },
    GetOption {
        name: String,
    },
    ToggleOption {
        name: String,
    },
    GetSchemaList,
    GetOptionList,
    SelectMenuOption {
        schema_id: String,
        name: String,
    },
    StartSync,
    GetSchemaIcons,
    ClearComposition,
    GetState,
    /// Start librime's full maintenance on its worker thread.
    StartRedeploy,
    /// Poll whether background maintenance has finished.
    PollRedeploy,
    /// Finalize/reinitialize librime and create a fresh session.
    FinishRedeploy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RedeployState {
    Running,
    Ready,
}

/// One-shot engine event. Only the resulting auxiliary text goes to the UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RimeNotification {
    OptionLabel(AuxiliaryKind, String),
    AsciiMode(bool),
    DeployStart,
    DeploySuccess,
    DeployFailure,
    SyncStart,
    SyncSuccess,
    SyncFailure,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RimeResponse {
    Updated {
        consumed: bool,
        commit: Option<String>,
        context: Box<InputContext>,
        status: InputStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notification: Option<RimeNotification>,
    },
    Bool(bool),
    Schemas(Vec<(String, String)>),
    Options(Vec<OptionSwitch>),
    SchemaIcons(SchemaIcons),
    Redeploy(RedeployState),
    Unit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionSwitch {
    pub name: String,
    pub label: String,
    pub checked: bool,
    pub group: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RimePortError {
    pub message: String,
}

impl std::fmt::Display for RimePortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RimePortError {}

/// Synchronous request/reply interface. An IPC transport can implement this
/// trait while retaining the same payload contract.
pub trait RimePort {
    fn request(&mut self, request: RimeRequest) -> Result<RimeResponse, RimePortError>;
}

/// Engine result, separate from the UI-owned view model and presentation state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RimeUpdate {
    pub consumed: bool,
    pub commit: Option<String>,
    pub context: InputContext,
    pub status: InputStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification: Option<RimeNotification>,
}

impl From<RimeUpdate> for RimeResponse {
    fn from(update: RimeUpdate) -> Self {
        Self::Updated {
            consumed: update.consumed,
            commit: update.commit,
            context: Box::new(update.context),
            status: update.status,
            notification: update.notification,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::key::{KeyAction, Modifiers};

    #[test]
    fn requests_and_view_models_roundtrip_as_json_payloads() {
        let request = RimeRequest::ProcessKey(KeyEvent {
            keysym: 0x4e,
            scan_code: 0x31,
            modifiers: Modifiers::from_bits(Modifiers::SHIFT),
            action: KeyAction::Press,
            repeat: false,
        });
        let encoded = serde_json::to_vec(&request).unwrap();
        let decoded: RimeRequest = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, request);

        let response = RimeResponse::Updated {
            consumed: true,
            commit: Some("你".into()),
            context: Box::default(),
            status: InputStatus::default(),
            notification: Some(RimeNotification::OptionLabel(
                AuxiliaryKind::FullShape,
                "全寬文字".into(),
            )),
        };
        let encoded = serde_json::to_vec(&response).unwrap();
        let decoded: RimeResponse = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, response);

        for request in [
            RimeRequest::StartRedeploy,
            RimeRequest::PollRedeploy,
            RimeRequest::FinishRedeploy,
        ] {
            let encoded = serde_json::to_vec(&request).unwrap();
            assert_eq!(
                serde_json::from_slice::<RimeRequest>(&encoded).unwrap(),
                request
            );
        }
        for state in [RedeployState::Running, RedeployState::Ready] {
            let response = RimeResponse::Redeploy(state);
            let encoded = serde_json::to_vec(&response).unwrap();
            assert_eq!(
                serde_json::from_slice::<RimeResponse>(&encoded).unwrap(),
                response
            );
        }
    }
}
