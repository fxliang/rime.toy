//! Host-side input and Rime orchestration, independent of platform hooks.

use super::notifications::Notifications;
use crate::protocol::key::KeyEvent;
use crate::protocol::model::{Rect, UiModel};
use crate::protocol::rime::{
    RedeployState, RimeNotification, RimePort, RimePortError, RimeRequest, RimeResponse, RimeUpdate,
};
use crate::protocol::view::{
    HostUiPort, UiAction, UiControlRequest, UiControlResponse, UiLinkError,
};
use std::time::Instant;

#[derive(Debug)]
pub enum HostError {
    Engine(RimePortError),
    Link(UiLinkError),
    UnexpectedResponse,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Engine(error) => write!(f, "engine: {error}"),
            Self::Link(error) => write!(f, "UI link: {error}"),
            Self::UnexpectedResponse => f.write_str("unexpected engine response"),
        }
    }
}

impl std::error::Error for HostError {}

pub struct AppHost<P: RimePort, T: HostUiPort> {
    port: P,
    ui_port: T,
    model: UiModel,
    pending_model: bool,
    redeploying: bool,
    notifications: Notifications,
    clear_pending: bool,
    app_options: super::app_options::ApplicationOptions,
    app_options_state_pending: bool,
    deployment_failed: bool,
    enabled: bool,
    syncing: bool,
    navigation: super::navigation::Navigation,
}

impl<P: RimePort, T: HostUiPort> AppHost<P, T> {
    pub fn new(port: P, ui_port: T) -> Self {
        Self::with_notifications(port, ui_port, "auto", 1200)
    }

    pub fn with_notifications(port: P, ui_port: T, language: &str, millis: u32) -> Self {
        Self {
            port,
            ui_port,
            model: UiModel::default(),
            pending_model: true,
            redeploying: false,
            notifications: Notifications::new(language, millis),
            clear_pending: false,
            app_options: Default::default(),
            app_options_state_pending: false,
            deployment_failed: false,
            enabled: true,
            syncing: false,
            navigation: Default::default(),
        }
    }

    pub fn model(&self) -> &UiModel {
        &self.model
    }
    pub fn needs_publish(&self) -> bool {
        self.pending_model
    }

    pub fn ui_port(&self) -> &T {
        &self.ui_port
    }

    pub fn reload_ui_config(&mut self) -> Result<(), UiLinkError> {
        self.navigation.invalidate(self.model.revision);
        self.ui_port.reload_config()
    }
    pub fn send_ui_control(&mut self, request: UiControlRequest) -> Result<(), UiLinkError> {
        self.ui_port.send_control(request)
    }
    pub fn try_ui_control_response(&mut self) -> Result<Option<UiControlResponse>, UiLinkError> {
        self.ui_port.try_control_response()
    }

    pub fn replace_ui_port(&mut self, port: T) {
        self.ui_port = port;
        self.navigation.invalidate(self.model.revision);
        self.pending_model = true;
    }

    pub fn is_redeploying(&self) -> bool {
        self.redeploying
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), HostError> {
        if self.enabled == enabled {
            return Ok(());
        }
        self.enabled = enabled;
        self.model.status.disabled = !enabled;
        self.input_target_changed()?;
        if enabled {
            self.sync_application_options()?;
        }
        Ok(())
    }

    /// Preserve entry snapshots when replacing live application rules.
    pub fn configure_app_options(
        &mut self,
        rules: std::collections::BTreeMap<String, std::collections::BTreeMap<String, bool>>,
    ) -> Result<(), String> {
        self.app_options
            .replace_rules(super::config::validate_app_options(rules)?);
        self.app_options.select(
            self.model
                .application
                .as_ref()
                .map(|app| app.executable.clone()),
        );
        self.app_options.schema(&self.model.status.schema_id);
        Ok(())
    }

    pub fn configure_notifications(&mut self, language: &str, millis: u32) {
        if self.notifications.deadline.is_some() {
            self.notifications.deadline = None;
            self.model.context.auxiliary = Default::default();
            self.model.context.auxiliary_kind = None;
            self.changed();
        }
        self.notifications = Notifications::new(language, millis);
    }

    pub fn deployment_failed(&self) -> bool {
        self.deployment_failed
    }

    pub fn set_application(
        &mut self,
        application: Option<crate::protocol::application::ApplicationInfo>,
    ) {
        let application = application.and_then(|mut app| {
            app.executable =
                crate::protocol::application::normalize_executable(&app.executable).ok()?;
            Some(app)
        });
        if self.model.application != application {
            self.app_options
                .select(application.as_ref().map(|app| app.executable.clone()));
            self.model.application = application;
            self.changed();
            self.navigation.invalidate(self.model.revision);
            crate::startup::event(format_args!("APPLICATION {:?}", self.model.application));
        }
    }

    pub fn sync_application_options(&mut self) -> Result<(), HostError> {
        if self.redeploying || !self.enabled || self.clear_pending {
            return Ok(());
        }
        if self
            .app_options
            .apply(&mut self.port)
            .map_err(HostError::Engine)?
        {
            self.app_options_state_pending = true;
        }
        if std::mem::take(&mut self.app_options_state_pending) {
            if let Err(error) = self.request(RimeRequest::GetState) {
                self.app_options_state_pending = true;
                return Err(error);
            }
        }
        Ok(())
    }

    /// Cancel the old target's composition without committing into the new
    /// target. Invalidate intents even when there was no visible composition.
    pub fn input_target_changed(&mut self) -> Result<(), HostError> {
        self.model.context = Default::default();
        self.model.status.composing = false;
        self.model.input_position = None;
        self.notifications.deadline = None;
        self.changed();
        self.navigation.invalidate(self.model.revision);
        self.navigation.clear_keys();
        self.clear_pending = !self.redeploying;
        self.clear_old_composition()
    }

    fn clear_old_composition(&mut self) -> Result<(), HostError> {
        if !self.clear_pending {
            return Ok(());
        }
        // Bypass notification merging: a queued option tip or commit belongs
        // to the old target too. On failure keep input gated until retry.
        match self
            .port
            .request(RimeRequest::ClearComposition)
            .map_err(HostError::Engine)?
        {
            RimeResponse::Updated { .. } => {
                self.clear_pending = false;
                Ok(())
            }
            _ => Err(HostError::UnexpectedResponse),
        }
    }

    /// Resolve scheme resources only during deferred refresh. File lookup must
    /// stay outside the input path and never overlap librime maintenance.
    pub fn refresh_schema_icons(&mut self) -> Result<(), HostError> {
        if self.redeploying
            || self.model.status.schema_id.is_empty()
            || self.model.schema_icons.generation != 0
        {
            return Ok(());
        }
        let RimeResponse::SchemaIcons(mut icons) = self.request(RimeRequest::GetSchemaIcons)?
        else {
            return Err(HostError::UnexpectedResponse);
        };
        self.changed();
        icons.generation = self.model.revision.max(1);
        self.model.schema_icons = icons;
        Ok(())
    }

    pub fn notification_deadline(&self) -> Option<Instant> {
        self.notifications.deadline
    }

    pub fn expire_notification(&mut self, now: Instant) -> bool {
        if !self.notification_deadline().is_some_and(|end| now >= end) {
            return false;
        }
        self.notifications.deadline = None;
        self.model.context.auxiliary = Default::default();
        self.model.context.auxiliary_kind = None;
        self.changed();
        true
    }

    /// Start librime's full maintenance asynchronously, clear the visible
    /// composition, and keep input bypassing the engine until completion.
    pub fn begin_redeploy(&mut self) -> Result<(), HostError> {
        self.begin_maintenance(RimeRequest::StartRedeploy)
    }

    pub fn begin_sync(&mut self) -> Result<(), HostError> {
        self.begin_maintenance(RimeRequest::StartSync)
    }

    fn begin_maintenance(&mut self, request: RimeRequest) -> Result<(), HostError> {
        if self.redeploying {
            return Ok(());
        }
        self.deployment_failed = false;
        self.syncing = matches!(request, RimeRequest::StartSync);
        match self.request(request)? {
            RimeResponse::Redeploy(RedeployState::Running) => {}
            _ => return Err(HostError::UnexpectedResponse),
        }
        self.redeploying = true;
        self.navigation.clear_keys();
        self.model.status.composing = false;
        let mut context = Default::default();
        self.notifications.merge(
            &self.model.context,
            &mut context,
            false,
            Some(if self.syncing {
                &RimeNotification::SyncStart
            } else {
                &RimeNotification::DeployStart
            }),
            Instant::now(),
        );
        if !self.enabled {
            context = Default::default();
        }
        self.model.context = context;
        self.changed();
        Ok(())
    }

    pub fn poll_redeploy(&mut self) -> Result<RedeployState, HostError> {
        if !self.redeploying {
            return Err(HostError::UnexpectedResponse);
        }
        match self.request(RimeRequest::PollRedeploy)? {
            RimeResponse::Redeploy(state) => Ok(state),
            _ => Err(HostError::UnexpectedResponse),
        }
    }

    /// Complete redeployment; a successful reply already carries the fresh
    /// session context/status and marks the model for publication.
    pub fn finish_redeploy(&mut self) -> Result<(), HostError> {
        if !self.redeploying {
            return Err(HostError::UnexpectedResponse);
        }
        // Never keep a "deploying" tip after an unknown outcome or failure.
        if self.notifications.deadline.take().is_some() {
            self.model.context.auxiliary = Default::default();
            self.model.context.auxiliary_kind = None;
            self.changed();
        }
        let result = self.request(RimeRequest::FinishRedeploy);
        self.redeploying = false;
        self.clear_pending = false;
        self.app_options.new_session();
        self.app_options_state_pending = false;
        match result? {
            RimeResponse::Updated { .. } => self.sync_application_options(),
            _ => Err(HostError::UnexpectedResponse),
        }
    }

    pub fn update_input_position(&mut self, rect: Rect) {
        if self.model.input_position != Some(rect) {
            self.model.input_position = Some(rect);
            self.changed();
        }
    }

    pub fn set_panel_position(&mut self, position: crate::protocol::model::PanelPosition) {
        if self.model.panel_position != position {
            self.model.panel_position = position;
            self.changed();
            self.navigation.invalidate(self.model.revision);
        }
    }

    fn changed(&mut self) {
        self.model.revision = self.model.revision.wrapping_add(1);
        self.pending_model = true;
        if self.model.context.candidates.is_empty()
            || self.model.status.disabled
            || self.redeploying
        {
            self.navigation.invalidate(self.model.revision);
        }
    }

    /// This path never calls the UI link or the view.
    pub fn request(&mut self, request: RimeRequest) -> Result<RimeResponse, HostError> {
        let finishing = matches!(request, RimeRequest::FinishRedeploy);
        let selecting_schema = matches!(request, RimeRequest::SelectSchema { .. });
        let changes_state = matches!(
            request,
            RimeRequest::SetOption { .. }
                | RimeRequest::ToggleOption { .. }
                | RimeRequest::SelectSchema { .. }
                | RimeRequest::SelectMenuOption { .. }
        );
        let mut response = self.port.request(request).map_err(HostError::Engine)?;
        if finishing
            && self.syncing
            && let RimeResponse::Updated { notification, .. } = &mut response
        {
            *notification = Some(
                if matches!(notification, Some(RimeNotification::DeployFailure)) {
                    RimeNotification::SyncFailure
                } else {
                    RimeNotification::SyncSuccess
                },
            );
        }
        if selecting_schema && matches!(response, RimeResponse::Unit | RimeResponse::Bool(true)) {
            self.app_options.reapply();
        }
        if changes_state && matches!(response, RimeResponse::Unit | RimeResponse::Bool(_)) {
            // Preserve the option API's reply while consuming its notification
            // with the new status, even if no further key is pressed.
            self.request(RimeRequest::GetState)?;
        }
        if let RimeResponse::Updated {
            context,
            status,
            notification,
            ..
        } = &response
        {
            if matches!(
                notification,
                Some(RimeNotification::DeployFailure | RimeNotification::SyncFailure)
            ) {
                self.deployment_failed = true;
            }
            let mut next = context.as_ref().clone();
            self.notifications.merge(
                &self.model.context,
                &mut next,
                status.composing,
                notification.as_ref(),
                Instant::now(),
            );
            if !self.enabled {
                next = Default::default();
            }
            self.model.context = next;
            if self.model.status.schema_id != status.schema_id || self.redeploying {
                self.model.schema_icons = Default::default();
            }
            let schema_changed = self.model.status.schema_id != status.schema_id;
            self.model.status = status.clone();
            self.model.status.disabled |= !self.enabled;
            self.app_options.schema(&status.schema_id);
            self.changed();
            if schema_changed {
                self.navigation.invalidate(self.model.revision);
            }
            self.sync_application_options()?;
        }
        Ok(response)
    }

    pub fn process_key(&mut self, key: KeyEvent) -> Result<RimeUpdate, HostError> {
        if self.redeploying || !self.enabled {
            // Pass the key through to the foreground app without touching the
            // engine while librime's maintenance worker owns its state.
            return Ok(RimeUpdate {
                consumed: false,
                commit: None,
                context: self.model.context.clone(),
                status: self.model.status.clone(),
                notification: None,
            });
        }
        self.clear_old_composition()?;
        self.sync_application_options()?;
        self.receive_presentation();
        let key = self
            .navigation
            .translate(key, !self.model.context.candidates.is_empty());
        self.apply_update(RimeRequest::ProcessKey(key))
    }

    /// Mailbox-only: no UI rendering or pipe I/O on the input path.
    fn receive_presentation(&mut self) {
        match self.ui_port.try_presentation() {
            Ok(Some(feedback)) => self.navigation.accept(feedback, self.model.revision),
            Ok(None) => {}
            Err(_) => self.navigation.invalidate(self.model.revision),
        }
    }

    fn apply_update(&mut self, request: RimeRequest) -> Result<RimeUpdate, HostError> {
        match self.request(request)? {
            RimeResponse::Updated {
                consumed,
                commit,
                context,
                status,
                notification,
            } => Ok(RimeUpdate {
                consumed,
                commit,
                context: *context,
                status,
                notification,
            }),
            _ => Err(HostError::UnexpectedResponse),
        }
    }

    /// Explicit publication; failure never changes a returned input result.
    pub fn publish_model(&mut self) -> Result<(), UiLinkError> {
        if self.pending_model {
            self.ui_port.publish_model(self.model.clone())?;
            self.pending_model = false;
        }
        Ok(())
    }

    /// At most one action per call. Stale actions are discarded, not replayed.
    pub fn process_ui_action(&mut self) -> Result<Option<RimeUpdate>, HostError> {
        self.receive_presentation();
        self.sync_application_options()?;
        let Some(intent) = self.ui_port.try_intent().map_err(HostError::Link)? else {
            return Ok(None);
        };
        if self.redeploying
            || !self.enabled
            || self.clear_pending
            || intent.revision != self.model.revision
        {
            return Ok(None);
        }
        let request = match intent.action {
            UiAction::HighlightCandidate(index) => RimeRequest::HighlightCandidate { index },
            UiAction::SelectCandidate(index) => RimeRequest::SelectCandidate { index },
            UiAction::ScrollCandidates { down } => RimeRequest::ScrollCandidates { down },
            UiAction::MoveCandidate { down } => RimeRequest::MoveCandidate { down },
        };
        self.apply_update(request).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::{AuxiliaryKind, InputContext, InputStatus, Text};
    use crate::protocol::view::{UiIntent, ViewHostPort};
    use crate::transport::local::local_ui_link;
    use crate::ui::{UiBackend, UiSession, UiSessionError};
    use std::collections::VecDeque;

    struct EnginePort {
        requests: Vec<RimeRequest>,
        replies: VecDeque<Result<RimeResponse, RimePortError>>,
    }

    impl RimePort for EnginePort {
        fn request(&mut self, request: RimeRequest) -> Result<RimeResponse, RimePortError> {
            self.requests.push(request);
            self.replies.pop_front().expect("unexpected engine call")
        }
    }

    fn reply(value: &str) -> Result<RimeResponse, RimePortError> {
        Ok(RimeResponse::Updated {
            consumed: true,
            commit: Some(value.into()),
            context: Box::new(InputContext {
                preedit: Text::new(value),
                ..InputContext::default()
            }),
            status: InputStatus::default(),
            notification: None,
        })
    }

    #[test]
    fn presentation_mapping_is_cleared_on_target_change_and_old_feedback_cannot_restore_it() {
        use crate::protocol::view::{NavigationKey, NavigationMap, UiPresentation};
        let (link, mut view) = local_ui_link();
        let update = || {
            Ok(RimeResponse::from(RimeUpdate {
                context: InputContext {
                    candidates: vec![crate::protocol::model::Candidate {
                        text: "one".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            }))
        };
        let mut host = AppHost::new(
            EnginePort {
                requests: Vec::new(),
                replies: VecDeque::from([update(), update(), update(), update()]),
            },
            link,
        );
        host.request(RimeRequest::GetState).unwrap();
        let old_revision = host.model.revision;
        let mut navigation = NavigationMap::default();
        navigation.0.swap(0, 1);
        view.publish_presentation(UiPresentation {
            revision: old_revision,
            navigation,
        })
        .unwrap();
        let key = KeyEvent {
            keysym: NavigationKey::Up.keysym(),
            scan_code: 0,
            modifiers: Default::default(),
            action: crate::protocol::key::KeyAction::Press,
            repeat: false,
        };
        host.process_key(key).unwrap();
        assert_eq!(
            host.port.requests.last(),
            Some(&RimeRequest::ProcessKey(KeyEvent {
                keysym: NavigationKey::Down.keysym(),
                ..key
            }))
        );
        host.input_target_changed().unwrap();
        // Even if cancellation is followed by a new candidate set, feedback
        // from the previous focus target must remain invalid.
        host.model
            .context
            .candidates
            .push(crate::protocol::model::Candidate::default());
        view.publish_presentation(UiPresentation {
            revision: old_revision,
            navigation,
        })
        .unwrap();
        host.process_key(key).unwrap();
        assert_eq!(
            host.port.requests.last(),
            Some(&RimeRequest::ProcessKey(key))
        );
    }

    #[test]
    fn disabling_cancels_composition_rejects_clicks_and_bypasses_engine_until_reenabled() {
        let (link, mut view) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                reply("old"),
                Ok(RimeUpdate::default().into()),
                Ok(RimeUpdate::default().into()),
                reply("new"),
            ]),
        };
        let mut host = AppHost::new(engine, link);
        host.request(RimeRequest::GetState).unwrap();
        let revision = host.model.revision;
        host.set_enabled(false).unwrap();
        assert!(host.model.context.is_empty() && host.model.status.disabled);
        let key = KeyEvent {
            keysym: 'a' as u32,
            scan_code: 0,
            modifiers: Default::default(),
            action: crate::protocol::key::KeyAction::Press,
            repeat: false,
        };
        assert!(!host.process_key(key).unwrap().consumed);
        view.send_intent(UiIntent {
            revision,
            action: UiAction::SelectCandidate(0),
        })
        .unwrap();
        assert!(host.process_ui_action().unwrap().is_none());
        assert_eq!(host.port.requests.len(), 2);
        host.set_enabled(true).unwrap();
        assert!(!host.model.status.disabled);
        assert!(host.process_key(key).unwrap().consumed);
        assert_eq!(host.port.requests.len(), 4);
    }

    #[test]
    fn reconfiguring_notifications_clears_only_host_tip_and_keeps_engine_context() {
        let (link, _) = local_ui_link();
        let mut update = RimeUpdate::default();
        update.notification = Some(RimeNotification::AsciiMode(true));
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([Ok(update.into()), reply("engine preedit")]),
        };
        let mut host = AppHost::with_notifications(engine, link, "en", 1200);
        host.request(RimeRequest::GetState).unwrap();
        assert!(host.notification_deadline().is_some());
        let revision = host.model.revision;
        host.configure_notifications("zh-CN", 0);
        assert!(host.model.context.is_empty());
        assert!(host.model.revision > revision);
        assert!(host.notification_deadline().is_none());
        host.request(RimeRequest::GetState).unwrap();
        let context = host.model.context.clone();
        host.configure_notifications("en", 500);
        assert_eq!(host.model.context, context);
    }

    #[test]
    fn deployment_failure_is_retained_independently_of_auxiliary_visibility() {
        let (link, _) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                Ok(RimeResponse::Redeploy(RedeployState::Running)),
                Ok(RimeUpdate {
                    notification: Some(RimeNotification::DeployFailure),
                    ..Default::default()
                }
                .into()),
            ]),
        };
        let mut host = AppHost::with_notifications(engine, link, "en", 0);
        host.begin_redeploy().unwrap();
        assert!(!host.deployment_failed());
        host.finish_redeploy().unwrap();
        assert!(host.deployment_failed());
        assert!(host.model.context.is_empty());
    }

    #[test]
    fn application_option_state_refresh_failure_retries_before_processing_new_input() {
        let (link, _) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                Ok(RimeResponse::Bool(false)),
                Ok(RimeResponse::Unit),
                Err(RimePortError {
                    message: "state unavailable".into(),
                }),
                Ok(RimeResponse::from(RimeUpdate::default())),
            ]),
        };
        let mut host = AppHost::new(engine, link);
        host.configure_app_options(std::collections::BTreeMap::from([(
            "editor.exe".into(),
            std::collections::BTreeMap::from([("ascii_mode".into(), true)]),
        )]))
        .unwrap();
        host.set_application(Some(crate::protocol::application::ApplicationInfo {
            executable: "EDITOR.EXE".into(),
        }));
        assert!(host.sync_application_options().is_err());
        host.sync_application_options().unwrap();
        assert_eq!(
            host.port.requests,
            [
                RimeRequest::GetOption {
                    name: "ascii_mode".into()
                },
                RimeRequest::SetOption {
                    name: "ascii_mode".into(),
                    enabled: true
                },
                RimeRequest::GetState,
                RimeRequest::GetState,
            ]
        );
        assert_eq!(host.model.application.unwrap().executable, "editor.exe");
    }

    #[test]
    fn target_change_cancels_composition_tip_position_and_queued_click_without_commit() {
        let (link, mut view) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                reply("old"),
                // A commit/notification drained by cancellation must be discarded.
                Ok(RimeResponse::from(RimeUpdate {
                    commit: Some("discard".into()),
                    notification: Some(RimeNotification::AsciiMode(true)),
                    ..Default::default()
                })),
                reply("new"),
            ]),
        };
        let mut host = AppHost::new(engine, link);
        host.request(RimeRequest::GetState).unwrap();
        host.model.status.composing = true;
        host.model.status.schema_id = "test".into();
        host.model.status.ascii_mode = true;
        host.update_input_position(Rect::default());
        host.notifications.deadline = Some(Instant::now());
        let old_revision = host.model.revision;
        view.send_intent(UiIntent {
            revision: old_revision,
            action: UiAction::SelectCandidate(0),
        })
        .unwrap();
        host.input_target_changed().unwrap();
        assert!(host.model.context.is_empty());
        assert!(!host.model.status.composing);
        assert_eq!(host.model.status.schema_id, "test");
        assert!(host.model.status.ascii_mode);
        assert!(host.model.input_position.is_none());
        assert!(host.notification_deadline().is_none());
        assert!(host.model.revision > old_revision);
        assert!(host.process_ui_action().unwrap().is_none());
        host.publish_model().unwrap();
        assert!(view.try_model().unwrap().unwrap().context.is_empty());
        let update = host.apply_update(RimeRequest::GetState).unwrap();
        assert_eq!(update.context.preedit.value, "new");
        assert_eq!(
            host.port.requests,
            vec![
                RimeRequest::GetState,
                RimeRequest::ClearComposition,
                RimeRequest::GetState,
            ]
        );
    }

    #[test]
    fn failed_target_clear_hides_ui_and_blocks_engine_input_until_retry_succeeds() {
        let (link, mut view) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                reply("old"),
                Err(RimePortError {
                    message: "clear failed".into(),
                }),
                Err(RimePortError {
                    message: "still failed".into(),
                }),
                Ok(RimeResponse::from(RimeUpdate::default())),
                reply("fresh"),
            ]),
        };
        let mut host = AppHost::new(engine, link);
        host.request(RimeRequest::GetState).unwrap();
        assert!(host.input_target_changed().is_err());
        host.publish_model().unwrap();
        assert!(view.try_model().unwrap().unwrap().context.is_empty());
        view.send_intent(UiIntent {
            revision: host.model.revision,
            action: UiAction::SelectCandidate(0),
        })
        .unwrap();
        assert!(host.process_ui_action().unwrap().is_none());
        let key = KeyEvent {
            keysym: 'a' as u32,
            scan_code: 0,
            modifiers: Default::default(),
            action: crate::protocol::key::KeyAction::Press,
            repeat: false,
        };
        assert!(host.process_key(key).is_err());
        assert!(host.model.context.is_empty());
        assert_eq!(
            host.process_key(key).unwrap().context.preedit.value,
            "fresh"
        );
        assert_eq!(
            host.port.requests,
            vec![
                RimeRequest::GetState,
                RimeRequest::ClearComposition,
                RimeRequest::ClearComposition,
                RimeRequest::ClearComposition,
                RimeRequest::ProcessKey(key),
            ]
        );
    }

    #[test]
    fn target_change_during_maintenance_invalidates_ui_without_calling_engine() {
        let (link, _) = local_ui_link();
        let mut host = AppHost::new(
            EnginePort {
                requests: Vec::new(),
                replies: VecDeque::new(),
            },
            link,
        );
        host.redeploying = true;
        host.model.context.preedit = Text::new("old");
        host.input_target_changed().unwrap();
        assert!(host.model.context.is_empty());
        assert!(!host.clear_pending);
        assert!(host.port.requests.is_empty());
    }

    #[derive(Default)]
    struct View {
        fail: bool,
        models: Vec<UiModel>,
    }

    impl UiBackend for View {
        type Error = &'static str;
        fn name(&self) -> &'static str {
            "test"
        }
        fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
            if self.fail {
                return Err("failed view");
            }
            self.models.push(model.clone());
            Ok(())
        }
    }

    #[test]
    fn auxiliary_notification_survives_release_and_expires_without_hiding_composition() {
        let (host_link, mut view) = local_ui_link();
        let notice = || {
            Ok(RimeResponse::from(RimeUpdate {
                notification: Some(RimeNotification::AsciiMode(true)),
                status: InputStatus {
                    ascii_mode: true,
                    ..Default::default()
                },
                ..Default::default()
            }))
        };
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                notice(),
                Ok(RimeResponse::from(RimeUpdate::default())),
                notice(),
                Ok(RimeResponse::from(RimeUpdate {
                    context: InputContext {
                        preedit: Text::new("ni‸"),
                        ..Default::default()
                    },
                    status: InputStatus {
                        composing: true,
                        ..Default::default()
                    },
                    notification: Some(RimeNotification::OptionLabel(
                        AuxiliaryKind::AsciiMode,
                        "ABC".into(),
                    )),
                    ..Default::default()
                })),
            ]),
        };
        let mut host = AppHost::with_notifications(engine, host_link, "zh_CN", 1200);
        host.request(RimeRequest::GetState).unwrap();
        let deadline = host.notification_deadline().unwrap();
        host.request(RimeRequest::GetState).unwrap();
        assert_eq!(host.notification_deadline(), Some(deadline));
        assert_eq!(
            host.model().context.auxiliary_kind,
            Some(AuxiliaryKind::AsciiMode)
        );
        host.publish_model().unwrap();
        assert_eq!(
            view.try_model().unwrap().unwrap().context.auxiliary,
            Text::new("英文")
        );
        assert!(!host.expire_notification(deadline - std::time::Duration::from_millis(1)));
        assert!(host.expire_notification(deadline));
        assert_eq!(host.model().context.auxiliary_kind, None);
        host.publish_model().unwrap();
        assert!(view.try_model().unwrap().unwrap().context.is_empty());
        host.request(RimeRequest::GetState).unwrap();
        let old_timer = host.notification_deadline().unwrap();
        host.request(RimeRequest::GetState).unwrap();
        assert!(!host.expire_notification(old_timer));
        assert_eq!(host.model().context.preedit.value, "ni‸");
        assert!(host.model().context.auxiliary.value.is_empty());
    }

    #[test]
    fn host_and_view_exchange_only_snapshots_and_versioned_intents() {
        let (host_link, view_link) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([reply("first"), reply("commit")]),
        };
        let mut host = AppHost::new(engine, host_link);
        let mut view = UiSession::new(view_link, View::default());
        let position = Rect {
            x: 20.0,
            y: 30.0,
            width: 1.0,
            height: 1.0,
        };
        host.update_input_position(position);
        let result = host.apply_update(RimeRequest::GetState).unwrap();
        assert_eq!(result.commit.as_deref(), Some("first"));
        assert!(view.ui().backend().models.is_empty());
        host.publish_model().unwrap();
        view.flush_ui().unwrap();
        assert_eq!(view.ui().model(), host.model());
        assert_eq!(view.ui().model().input_position, Some(position));
        assert!(view.dispatch_action(UiAction::SelectCandidate(2)).unwrap());
        let result = host.process_ui_action().unwrap().unwrap();
        assert_eq!(result.commit.as_deref(), Some("commit"));
        assert_eq!(
            host.port.requests[1],
            RimeRequest::SelectCandidate { index: 2 }
        );
        assert!(host.process_ui_action().unwrap().is_none());
        host.publish_model().unwrap();
        view.flush_ui().unwrap();
        assert_eq!(view.ui().model().context.preedit.value, "commit");
        assert_eq!(host.port.requests.len(), 2);
    }

    #[test]
    fn delayed_view_gets_latest_snapshot_and_failure_cannot_lose_commit() {
        let (host_link, view_link) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([reply("one"), reply("two")]),
        };
        let mut host = AppHost::new(engine, host_link);
        let mut view = UiSession::new(
            view_link,
            View {
                fail: true,
                ..View::default()
            },
        );
        let one = host.apply_update(RimeRequest::GetState).unwrap();
        host.publish_model().unwrap();
        let two = host.apply_update(RimeRequest::GetState).unwrap();
        host.publish_model().unwrap();
        assert_eq!(one.commit.as_deref(), Some("one"));
        assert_eq!(two.commit.as_deref(), Some("two"));
        assert!(matches!(
            view.flush_ui(),
            Err(UiSessionError::View("failed view"))
        ));
        assert_eq!(view.ui().model().context.preedit.value, "two");
        assert!(!view.dispatch_action(UiAction::SelectCandidate(0)).unwrap());
        view.ui_mut().backend_mut().fail = false;
        view.flush_ui().unwrap();
        view.flush_ui().unwrap();
        assert_eq!(view.ui().backend().models.len(), 1);
        assert_eq!(view.ui().backend().models[0].context.preedit.value, "two");
        assert_eq!(host.port.requests.len(), 2);
    }

    #[test]
    fn disconnected_ui_does_not_block_input_and_stale_actions_do_not_call_engine() {
        let (host_link, mut view_link) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([reply("one")]),
        };
        let mut host = AppHost::new(engine, host_link);
        host.publish_model().unwrap();
        let initial = view_link.try_model().unwrap().unwrap();
        // Simulate an IPC action for an older displayed snapshot.
        let intent = UiIntent {
            revision: initial.revision,
            action: UiAction::SelectCandidate(0),
        };
        let bytes = serde_json::to_vec(&intent).unwrap();
        view_link
            .send_intent(serde_json::from_slice(&bytes).unwrap())
            .unwrap();
        drop(view_link);
        let update = host.apply_update(RimeRequest::GetState).unwrap();
        assert_eq!(update.commit.as_deref(), Some("one"));
        assert!(host.publish_model().is_err());
        assert!(host.needs_publish());
        assert!(host.process_ui_action().unwrap().is_none());
        assert_eq!(host.port.requests.len(), 1);
    }

    #[test]
    fn replacing_ui_connection_publishes_latest_model_and_discards_old_intents() {
        let (host_link, mut old_view) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([reply("latest")]),
        };
        let mut host = AppHost::new(engine, host_link);
        host.apply_update(RimeRequest::GetState).unwrap();
        host.publish_model().unwrap();
        old_view
            .send_intent(UiIntent {
                revision: host.model().revision,
                action: UiAction::SelectCandidate(0),
            })
            .unwrap();
        let (new_host, mut new_view) = local_ui_link();
        host.replace_ui_port(new_host);
        assert!(host.needs_publish());
        host.publish_model().unwrap();
        assert_eq!(new_view.try_model().unwrap().unwrap(), *host.model());
        assert!(host.process_ui_action().unwrap().is_none());
        assert_eq!(host.port.requests.len(), 1);
        assert!(
            old_view
                .send_intent(UiIntent {
                    revision: host.model().revision,
                    action: UiAction::SelectCandidate(0),
                })
                .is_err()
        );
    }

    #[test]
    fn engine_disconnect_leaves_model_unchanged() {
        let (host_link, _view_link) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([Err(RimePortError {
                message: "disconnected".into(),
            })]),
        };
        let mut host = AppHost::new(engine, host_link);
        let original = host.model().clone();
        assert!(matches!(
            host.request(RimeRequest::GetState),
            Err(HostError::Engine(_))
        ));
        assert_eq!(host.model(), &original);
    }

    #[test]
    fn redeploy_bypasses_input_then_publishes_fresh_session_state() {
        use crate::protocol::key::{KeyAction, KeyEvent, Modifiers};

        let (host_link, _view_link) = local_ui_link();
        let fresh_status = InputStatus {
            schema_id: "luna_pinyin".into(),
            ascii_mode: false,
            ..InputStatus::default()
        };
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                reply("before"),
                Ok(RimeResponse::Redeploy(RedeployState::Running)),
                Ok(RimeResponse::Redeploy(RedeployState::Running)),
                Ok(RimeResponse::Redeploy(RedeployState::Ready)),
                Ok(RimeResponse::Updated {
                    consumed: false,
                    commit: None,
                    context: Box::new(InputContext {
                        preedit: Text::new("fresh"),
                        ..InputContext::default()
                    }),
                    status: fresh_status.clone(),
                    notification: None,
                }),
            ]),
        };
        let mut host = AppHost::new(engine, host_link);
        host.update_input_position(Rect {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        });
        host.apply_update(RimeRequest::GetState).unwrap();
        let before = host.model().clone();
        host.begin_redeploy().unwrap();
        assert!(host.is_redeploying());
        assert!(host.model().context.preedit.value.is_empty());
        assert_eq!(host.model().status, before.status);
        assert_eq!(host.model().input_position, before.input_position);
        assert_ne!(host.model().revision, before.revision);
        assert!(host.needs_publish());

        let calls = host.port.requests.len();
        let update = host
            .process_key(KeyEvent {
                keysym: b'a' as u32,
                scan_code: 0,
                modifiers: Modifiers::default(),
                action: KeyAction::Press,
                repeat: false,
            })
            .unwrap();
        assert!(!update.consumed);
        assert!(update.commit.is_none());
        assert_eq!(host.port.requests.len(), calls);

        host.begin_redeploy().unwrap(); // idempotent while active
        assert_eq!(host.port.requests.len(), calls);
        assert_eq!(host.poll_redeploy().unwrap(), RedeployState::Running);
        assert_eq!(host.poll_redeploy().unwrap(), RedeployState::Ready);
        host.finish_redeploy().unwrap();
        assert!(!host.is_redeploying());
        assert_eq!(host.model().context.preedit.value, "fresh");
        assert_eq!(host.model().status, fresh_status);
        assert_eq!(
            &host.port.requests[1..],
            [
                RimeRequest::StartRedeploy,
                RimeRequest::PollRedeploy,
                RimeRequest::PollRedeploy,
                RimeRequest::FinishRedeploy
            ]
        );
    }

    #[test]
    fn redeploy_start_failure_keeps_model_and_input_available() {
        let (host_link, _view_link) = local_ui_link();
        let engine = EnginePort {
            requests: Vec::new(),
            replies: VecDeque::from([
                reply("before"),
                Err(RimePortError {
                    message: "start_maintenance failed".into(),
                }),
                reply("after"),
            ]),
        };
        let mut host = AppHost::new(engine, host_link);
        host.apply_update(RimeRequest::GetState).unwrap();
        let before = host.model().clone();
        assert!(host.begin_redeploy().is_err());
        assert!(!host.is_redeploying());
        assert_eq!(host.model(), &before);
        let after = host.apply_update(RimeRequest::GetState).unwrap();
        assert_eq!(after.commit.as_deref(), Some("after"));
    }
}
