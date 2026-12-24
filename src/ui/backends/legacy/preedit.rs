//! Presentation-only preedit selection. The engine model remains untouched.
use super::{CompositionStyle, settings::PreeditType};
use crate::protocol::model::{InputContext, Text};

pub(super) fn display_context(context: &InputContext, style: &CompositionStyle) -> InputContext {
    let mut next = context.clone();
    match style.preedit_type {
        PreeditType::Composition => {}
        PreeditType::Preview => {
            if !context.preedit.value.is_empty() || !context.candidates.is_empty() {
                let value = context.commit_preview.clone().unwrap_or_default();
                let end = value.len();
                next.preedit = Text {
                    value,
                    highlight: Some((0, end)),
                    cursor: Some(end),
                };
            }
        }
        PreeditType::PreviewAll
            if !context.preedit.value.is_empty() || !context.candidates.is_empty() =>
        {
            next.preedit.value.push_str("  [");
            for (i, candidate) in context.candidates.iter().enumerate() {
                next.preedit.value.push(' ');
                if i == context.highlighted {
                    next.preedit.value.push_str(if style.mark_text.is_empty() {
                        "*"
                    } else {
                        &style.mark_text
                    });
                }
                if style.label_font_size > 0.0 {
                    next.preedit
                        .value
                        .push_str(&style.label_format.render(&candidate.label));
                }
                next.preedit.value.push_str(&candidate.text);
                next.preedit.value.push(' ');
                if style.comment_font_size > 0.0 {
                    next.preedit.value.push_str(&candidate.comment);
                }
            }
            next.preedit.value.push(']');
        }
        PreeditType::PreviewAll => {}
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::Candidate;
    #[test]
    fn preview_uses_utf8_offsets_and_all_preserves_original_selection_and_model() {
        let original = InputContext {
            preedit: Text {
                value: "ni".into(),
                highlight: Some((0, 2)),
                cursor: Some(2),
            },
            commit_preview: Some("你好🙂".into()),
            candidates: vec![Candidate {
                label: "1".into(),
                text: "你好".into(),
                comment: "注".into(),
            }],
            ..Default::default()
        };
        let mut style = CompositionStyle {
            preedit_type: PreeditType::Preview,
            ..Default::default()
        };
        let preview = display_context(&original, &style);
        assert_eq!(preview.preedit.value, "你好🙂");
        assert_eq!(preview.preedit.cursor, Some("你好🙂".len()));
        style.preedit_type = PreeditType::PreviewAll;
        let all = display_context(&original, &style);
        assert_eq!(all.preedit.value, "ni  [ *1.你好 注]");
        assert_eq!(all.preedit.highlight, original.preedit.highlight);
        assert_eq!(original.preedit.value, "ni");
        assert_eq!(all.candidates, original.candidates);
    }
}
