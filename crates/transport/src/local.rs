//! In-process transport. Model snapshots coalesce; actions remain FIFO.

use crate::protocol::model::UiModel;
use crate::protocol::view::{HostUiPort, UiIntent, UiLinkError, UiPresentation, ViewHostPort};
use std::sync::{Arc, Mutex, mpsc};

#[derive(Default)]
struct Mailbox {
    presentation: Option<UiPresentation>,
    reload_config: bool,
    model: Option<UiModel>,
    host_alive: bool,
    view_alive: bool,
}

pub struct LocalHostUiPort {
    mailbox: Arc<Mutex<Mailbox>>,
    intents: mpsc::Receiver<UiIntent>,
}

pub struct LocalViewHostPort {
    mailbox: Arc<Mutex<Mailbox>>,
    intents: mpsc::Sender<UiIntent>,
}

pub fn local_ui_link() -> (LocalHostUiPort, LocalViewHostPort) {
    let mailbox = Arc::new(Mutex::new(Mailbox {
        host_alive: true,
        view_alive: true,
        ..Mailbox::default()
    }));
    let (sender, receiver) = mpsc::channel();
    (
        LocalHostUiPort {
            mailbox: mailbox.clone(),
            intents: receiver,
        },
        LocalViewHostPort {
            mailbox,
            intents: sender,
        },
    )
}

fn disconnected() -> UiLinkError {
    UiLinkError {
        message: "UI link disconnected".into(),
    }
}

impl HostUiPort for LocalHostUiPort {
    fn try_presentation(&mut self) -> Result<Option<UiPresentation>, UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if !mailbox.view_alive {
            return Err(disconnected());
        }
        Ok(mailbox.presentation.take())
    }
    fn reload_config(&mut self) -> Result<(), UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if !mailbox.view_alive {
            return Err(disconnected());
        }
        mailbox.reload_config = true;
        Ok(())
    }
    fn publish_model(&mut self, model: UiModel) -> Result<(), UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if !mailbox.view_alive {
            return Err(disconnected());
        }
        mailbox.model = Some(model);
        Ok(())
    }

    fn try_intent(&mut self) -> Result<Option<UiIntent>, UiLinkError> {
        match self.intents.try_recv() {
            Ok(intent) => Ok(Some(intent)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(disconnected()),
        }
    }
}

impl ViewHostPort for LocalViewHostPort {
    fn publish_presentation(&mut self, presentation: UiPresentation) -> Result<(), UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if !mailbox.host_alive {
            return Err(disconnected());
        }
        mailbox.presentation = Some(presentation);
        Ok(())
    }
    fn take_config_reload(&mut self) -> Result<bool, UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if !mailbox.host_alive {
            return Err(disconnected());
        }
        Ok(std::mem::take(&mut mailbox.reload_config))
    }
    fn try_model(&mut self) -> Result<Option<UiModel>, UiLinkError> {
        let mut mailbox = self.mailbox.lock().map_err(|_| disconnected())?;
        if let Some(model) = mailbox.model.take() {
            return Ok(Some(model));
        }
        if !mailbox.host_alive {
            return Err(disconnected());
        }
        Ok(None)
    }

    fn send_intent(&mut self, intent: UiIntent) -> Result<(), UiLinkError> {
        self.intents.send(intent).map_err(|_| disconnected())
    }
}

impl Drop for LocalHostUiPort {
    fn drop(&mut self) {
        if let Ok(mut mailbox) = self.mailbox.lock() {
            mailbox.host_alive = false;
        }
    }
}

impl Drop for LocalViewHostPort {
    fn drop(&mut self) {
        if let Ok(mut mailbox) = self.mailbox.lock() {
            mailbox.view_alive = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_coalesces_without_dropping_actions_and_disconnect_discards_feedback() {
        let (mut host, mut view) = local_ui_link();
        for revision in 1..100 {
            view.publish_presentation(UiPresentation {
                revision,
                navigation: Default::default(),
            })
            .unwrap();
        }
        view.send_intent(UiIntent {
            revision: 99,
            action: crate::protocol::view::UiAction::SelectCandidate(1),
        })
        .unwrap();
        assert_eq!(host.try_presentation().unwrap().unwrap().revision, 99);
        assert!(host.try_intent().unwrap().is_some());
        view.publish_presentation(UiPresentation {
            revision: 100,
            navigation: Default::default(),
        })
        .unwrap();
        drop(view);
        assert!(host.try_presentation().is_err());
    }

    #[test]
    fn reload_coalesces_without_changing_models_or_intents() {
        let (mut host, mut view) = local_ui_link();
        let model = UiModel {
            revision: 42,
            ..Default::default()
        };
        host.publish_model(model.clone()).unwrap();
        host.reload_config().unwrap();
        host.reload_config().unwrap();
        assert!(view.take_config_reload().unwrap());
        assert!(!view.take_config_reload().unwrap());
        assert_eq!(view.try_model().unwrap(), Some(model));
        assert!(host.try_intent().unwrap().is_none());
        drop(view);
        assert!(host.reload_config().is_err());
    }
}
