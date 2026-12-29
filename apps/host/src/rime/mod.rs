//! Local librime service adapter. This module has no UI dependencies.

mod engine;
mod notifications;
mod options;

pub use engine::{EngineError, RimeEngine};

use crate::protocol::key::{KeyAction, KeyEvent, Modifiers};
use crate::protocol::rime::{RedeployState, RimePort, RimePortError, RimeRequest, RimeResponse};

/// In-process adapter around the thread-affine librime owner.
pub struct LocalRimePort {
    engine: RimeEngine,
}

impl LocalRimePort {
    pub fn new(engine: RimeEngine) -> Self {
        Self { engine }
    }

    fn updated(
        &mut self,
        consumed: bool,
        commit: Option<String>,
    ) -> Result<RimeResponse, RimePortError> {
        let (context, status) = self.engine.input_state().map_err(port_error)?;
        Ok(RimeResponse::Updated {
            consumed,
            commit,
            context: Box::new(context),
            status,
            notification: self.engine.take_notification(),
        })
    }
}

impl RimePort for LocalRimePort {
    fn request(&mut self, request: RimeRequest) -> Result<RimeResponse, RimePortError> {
        match request {
            RimeRequest::HighlightCandidate { index } => {
                let (context, _) = self.engine.input_state().map_err(port_error)?;
                let consumed =
                    index < context.candidates.len() && self.engine.highlight_candidate(index);
                self.updated(consumed, None)
            }
            RimeRequest::ProcessKey(event) => self
                .engine
                .update_key(event)
                .map(RimeResponse::from)
                .map_err(port_error),
            RimeRequest::SelectCandidate { index } => {
                if !self.engine.select_candidate(index) {
                    return Err(RimePortError {
                        message: "Rime rejected candidate selection".into(),
                    });
                }
                let commit = self.engine.take_commit();
                self.updated(true, commit)
            }
            RimeRequest::ScrollCandidates { down } => {
                let consumed = self.engine.change_page(down);
                let commit = self.engine.take_commit();
                self.updated(consumed, commit)
            }
            RimeRequest::MoveCandidate { down } => {
                let (context, _) = self.engine.input_state().map_err(port_error)?;
                let next = if down {
                    context.highlighted.checked_add(1)
                } else {
                    context.highlighted.checked_sub(1)
                };
                if let Some(index) = next.filter(|&i| i < context.candidates.len()) {
                    let consumed = self.engine.highlight_candidate(index);
                    return self.updated(consumed, None);
                }
                self.engine
                    .update_key(KeyEvent {
                        keysym: if down { 0xff54 } else { 0xff52 },
                        scan_code: 0,
                        modifiers: Modifiers::default(),
                        action: KeyAction::Press,
                        repeat: false,
                    })
                    .map(RimeResponse::from)
                    .map_err(port_error)
            }
            RimeRequest::SelectSchema { schema_id } => self
                .engine
                .select_schema(&schema_id)
                .map(RimeResponse::Bool)
                .map_err(port_error),
            RimeRequest::SetOption { name, enabled } => self
                .engine
                .set_option(&name, enabled)
                .map(|()| RimeResponse::Unit)
                .map_err(port_error),
            RimeRequest::GetOption { name } => self
                .engine
                .get_option(&name)
                .map(RimeResponse::Bool)
                .map_err(port_error),
            RimeRequest::ToggleOption { name } => self
                .engine
                .toggle_option(&name)
                .map(RimeResponse::Bool)
                .map_err(port_error),
            RimeRequest::GetSchemaList => Ok(RimeResponse::Schemas(self.engine.schema_list())),
            RimeRequest::GetOptionList => Ok(RimeResponse::Options(self.engine.option_switches())),
            RimeRequest::SelectMenuOption { schema_id, name } => self
                .engine
                .select_menu_option(&schema_id, &name)
                .map(|()| RimeResponse::Unit)
                .map_err(port_error),
            RimeRequest::StartSync => self
                .engine
                .start_sync()
                .map(|()| RimeResponse::Redeploy(RedeployState::Running))
                .map_err(port_error),
            RimeRequest::GetSchemaIcons => {
                Ok(RimeResponse::SchemaIcons(self.engine.schema_icons()))
            }
            RimeRequest::ClearComposition => {
                self.engine.clear_composition();
                let commit = self.engine.take_commit();
                self.updated(true, commit)
            }
            RimeRequest::GetState => self.updated(false, None),
            RimeRequest::StartRedeploy => self
                .engine
                .start_redeploy()
                .map(|()| RimeResponse::Redeploy(RedeployState::Running))
                .map_err(port_error),
            RimeRequest::PollRedeploy => {
                Ok(RimeResponse::Redeploy(if self.engine.redeploy_ready() {
                    RedeployState::Ready
                } else {
                    RedeployState::Running
                }))
            }
            RimeRequest::FinishRedeploy => {
                self.engine.finish_redeploy().map_err(port_error)?;
                self.updated(false, None)
            }
        }
    }
}

fn port_error(error: EngineError) -> RimePortError {
    RimePortError {
        message: error.to_string(),
    }
}
