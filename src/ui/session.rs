//! View-side base: receives model snapshots and returns semantic intents.
//! No engine port, physical key events, consumed result, or commit lives here.

use super::{PointerEvent, UiAction, UiBackend, UiController};
use crate::protocol::view::{
    UiControlRequest, UiControlResponse, UiIntent, UiLinkError, UiPresentation, ViewHostPort,
};

#[derive(Debug)]
pub enum UiSessionError<E> {
    Link(UiLinkError),
    View(E),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::UiModel;
    use crate::protocol::view::{HostUiPort, NavigationMap};
    use crate::transport::local::{LocalViewHostPort, local_ui_link};

    struct Link {
        port: LocalViewHostPort,
        fail: bool,
    }
    impl ViewHostPort for Link {
        fn try_model(&mut self) -> Result<Option<UiModel>, UiLinkError> {
            self.port.try_model()
        }
        fn send_intent(&mut self, intent: UiIntent) -> Result<(), UiLinkError> {
            self.port.send_intent(intent)
        }
        fn publish_presentation(
            &mut self,
            presentation: UiPresentation,
        ) -> Result<(), UiLinkError> {
            if self.fail {
                return Err(UiLinkError {
                    message: "retry".into(),
                });
            }
            self.port.publish_presentation(presentation)
        }
    }
    #[derive(Default)]
    struct View {
        fail: bool,
        navigation: NavigationMap,
        updates: usize,
    }
    impl UiBackend for View {
        type Error = ();
        fn name(&self) -> &'static str {
            "feedback-test"
        }
        fn update(&mut self, _: &UiModel) -> Result<(), ()> {
            if self.fail {
                return Err(());
            }
            self.updates += 1;
            Ok(())
        }
        fn navigation_map(&self) -> NavigationMap {
            self.navigation
        }
    }
    #[test]
    fn feedback_follows_successful_presentation_retries_send_and_includes_same_revision_repaint() {
        let (mut host, port) = local_ui_link();
        let mut session = UiSession::new(
            Link { port, fail: false },
            View {
                fail: true,
                ..Default::default()
            },
        );
        host.publish_model(UiModel {
            revision: 7,
            ..Default::default()
        })
        .unwrap();
        assert!(matches!(session.flush_ui(), Err(UiSessionError::View(()))));
        assert!(host.try_presentation().unwrap().is_none());
        session.ui.backend_mut().fail = false;
        session.ui.backend_mut().navigation.0.swap(0, 1);
        session.link.fail = true;
        assert!(matches!(session.flush_ui(), Err(UiSessionError::Link(_))));
        assert_eq!(session.ui.backend().updates, 1);
        session.link.fail = false;
        session.flush_ui().unwrap();
        assert_eq!(session.ui.backend().updates, 1);
        assert_eq!(
            host.try_presentation().unwrap().unwrap().navigation,
            session.ui.backend().navigation
        );
        session.ui.backend_mut().navigation = Default::default();
        session.ui.mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(
            host.try_presentation().unwrap(),
            Some(UiPresentation {
                revision: 7,
                navigation: Default::default()
            })
        );
        session.flush_ui().unwrap();
        assert!(host.try_presentation().unwrap().is_none());
    }
}

pub struct UiSession<T: ViewHostPort, B: UiBackend> {
    link: T,
    ui: UiController<B>,
    received_model: bool,
    pending_presentation: Option<UiPresentation>,
}

impl<T: ViewHostPort, B: UiBackend> UiSession<T, B> {
    pub fn take_config_reload(&mut self) -> Result<bool, UiLinkError> {
        self.link.take_config_reload()
    }
    pub fn try_control_request(&mut self) -> Result<Option<UiControlRequest>, UiLinkError> {
        self.link.try_control_request()
    }
    pub fn send_control_response(
        &mut self,
        response: UiControlResponse,
    ) -> Result<(), UiLinkError> {
        self.link.send_control_response(response)
    }
    pub fn new(link: T, backend: B) -> Self {
        Self {
            link,
            ui: UiController::new(backend),
            received_model: false,
            pending_presentation: None,
        }
    }

    /// Called by the view event loop; retains dirty state on rendering failure.
    pub fn flush_ui(&mut self) -> Result<(), UiSessionError<B::Error>> {
        if let Some(model) = self.link.try_model().map_err(UiSessionError::Link)?
            && (!self.received_model || model.revision > self.ui.model().revision)
        {
            if !self.received_model {
                crate::startup::event(format_args!(
                    "UI FIRST MODEL APPLIED revision={}",
                    model.revision
                ));
            }
            self.ui.stage_model(model);
            self.received_model = true;
        }
        let presenting = self.received_model && self.ui.needs_refresh();
        self.ui.flush().map_err(UiSessionError::View)?;
        if presenting {
            self.pending_presentation = Some(UiPresentation {
                revision: self.ui.model().revision,
                navigation: self.ui.backend().navigation_map(),
            });
        }
        if let Some(presentation) = &self.pending_presentation {
            self.link
                .publish_presentation(presentation.clone())
                .map_err(UiSessionError::Link)?;
            self.pending_presentation = None;
        }
        Ok(())
    }

    /// Scripted/external views may send an intent without synthesizing a click.
    pub fn dispatch_action(&mut self, action: UiAction) -> Result<bool, UiLinkError> {
        if !self.received_model || self.ui.needs_refresh() {
            return Ok(false);
        }
        self.link.send_intent(UiIntent {
            revision: self.ui.model().revision,
            action,
        })?;
        Ok(true)
    }

    /// Returns whether an engine intent was sent. A local interaction may
    /// instead mark the view dirty; event loops should then call `flush_ui`.
    pub fn handle_pointer(&mut self, event: PointerEvent) -> Result<bool, UiLinkError> {
        self.handle_surface_pointer(super::render::SurfaceId::Main, event)
    }

    pub fn handle_surface_pointer(
        &mut self,
        surface: super::render::SurfaceId,
        event: PointerEvent,
    ) -> Result<bool, UiLinkError> {
        let ready = self.received_model && self.ui.accepts_pointer();
        if !ready
            && !matches!(
                event,
                PointerEvent::LeftRelease { .. } | PointerEvent::Cancel
            )
        {
            return Ok(false);
        }
        let Some(action) = self.ui.handle_surface_pointer(surface, event) else {
            return Ok(matches!(
                event,
                PointerEvent::LeftRelease { .. } | PointerEvent::Cancel
            ));
        };
        if !ready {
            return Ok(false);
        }
        self.link.send_intent(UiIntent {
            revision: self.ui.model().revision,
            action,
        })?;
        Ok(true)
    }

    pub fn ui(&self) -> &UiController<B> {
        &self.ui
    }
    pub fn ui_mut(&mut self) -> &mut UiController<B> {
        &mut self.ui
    }
}
