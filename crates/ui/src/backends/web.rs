//! Input-method semantics for HTML/JS backends. No HWND or browser ownership.
use crate::{UiAction, UiModel};
use serde::Deserialize;

pub const ABI_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    Resize {
        revision: String,
        width: f64,
        height: f64,
    },
    Select {
        revision: String,
        index: usize,
    },
    Highlight {
        revision: String,
        index: usize,
    },
    Page {
        revision: String,
        down: bool,
    },
}

pub enum Event {
    Resize(f64, f64),
    Action(UiAction),
}

pub struct WebBackend {
    pub id: String,
    pub settings: serde_json::Value,
    pub dark: bool,
    pub model: UiModel,
}

impl WebBackend {
    pub fn new(id: String, settings: serde_json::Value) -> Self {
        Self {
            id,
            settings,
            dark: crate::theme::apps_use_dark_mode(),
            model: UiModel::default(),
        }
    }

    pub fn visible(&self) -> bool {
        !self.model.status.disabled && !self.model.context.is_empty()
    }

    pub fn snapshot(&self) -> serde_json::Value {
        let mut model = serde_json::to_value(&self.model).expect("finite UI model");
        // JavaScript numbers cannot represent every u64 revision.
        model["revision"] = self.model.revision.to_string().into();
        serde_json::json!({ "type": "update", "abi_version": ABI_VERSION,
            "model": model, "settings": self.settings, "dark": self.dark })
    }

    pub fn message(&self, text: &str) -> Option<Event> {
        if text.len() > 4096 || !self.visible() {
            return None;
        }
        let message: Message = serde_json::from_str(text).ok()?;
        let revision = match &message {
            Message::Resize { revision, .. }
            | Message::Select { revision, .. }
            | Message::Highlight { revision, .. }
            | Message::Page { revision, .. } => revision,
        };
        if *revision != self.model.revision.to_string() {
            return None;
        }
        match message {
            Message::Resize { width, height, .. }
                if width.is_finite()
                    && height.is_finite()
                    && (1.0..=4096.0).contains(&width)
                    && (1.0..=4096.0).contains(&height) =>
            {
                Some(Event::Resize(width, height))
            }
            Message::Select { index, .. } if index < self.model.context.candidates.len() => {
                Some(Event::Action(UiAction::SelectCandidate(index)))
            }
            Message::Highlight { index, .. } if index < self.model.context.candidates.len() => {
                Some(Event::Action(UiAction::HighlightCandidate(index)))
            }
            Message::Page { down, .. }
                if !self.model.context.candidates.is_empty()
                    && if down {
                        self.model.context.total_pages == 0
                            || self.model.context.page.saturating_add(1)
                                < self.model.context.total_pages
                    } else {
                        self.model.context.page > 0
                    } =>
            {
                Some(Event::Action(UiAction::ScrollCandidates { down }))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bridge_rejects_stale_indices_hidden_models_and_invalid_sizes() {
        let mut backend = WebBackend::new("web:test".into(), serde_json::json!({}));
        backend.model.revision = u64::MAX;
        backend.model.context.candidates.push(Default::default());
        assert_eq!(
            backend.snapshot()["model"]["revision"],
            u64::MAX.to_string()
        );
        let message = |tail: &str| format!("{{\"revision\":\"{}\",{tail}}}", u64::MAX);
        assert!(matches!(
            backend.message(&message("\"type\":\"select\",\"index\":0")),
            Some(Event::Action(UiAction::SelectCandidate(0)))
        ));
        assert!(
            backend
                .message(&message("\"type\":\"select\",\"index\":1"))
                .is_none()
        );
        assert!(
            backend
                .message(r#"{"type":"select","revision":"0","index":0}"#)
                .is_none()
        );
        assert!(
            backend
                .message(&message("\"type\":\"resize\",\"width\":0,\"height\":20"))
                .is_none()
        );
        assert!(
            backend
                .message(&message("\"type\":\"resize\",\"width\":5000,\"height\":20"))
                .is_none()
        );
        backend.model.status.disabled = true;
        assert!(
            backend
                .message(&message("\"type\":\"select\",\"index\":0"))
                .is_none()
        );
    }
}
