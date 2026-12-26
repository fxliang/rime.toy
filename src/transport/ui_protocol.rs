//! UI v1 wire adapter. Domain models keep their existing UTF-8 byte offsets;
//! wire text ranges are validated UTF-16 code-unit offsets.
use crate::protocol::{application::ApplicationInfo, model::*, view::*};
use bytes::{Buf, BytesMut};
use prost::Message;
use prost_types::{ListValue, Struct, Value, value::Kind};
use std::{io, path::PathBuf};

pub(super) mod wire {
    include!("generated/rime.toy.ui.v1.rs");
}
pub(super) use wire::frame::Body;
pub(super) const VERSION: u32 = 1;
pub(super) const UI_UTF8: u32 = 1;
pub(super) const MAX_FRAME: usize = 2 * 1024 * 1024;
// Dynamic backend catalogs and settings schemas can exceed a few KiB.
pub(super) const MAX_CONTROL: usize = 64 * 1024;
const MAX_TEXT: usize = 1024 * 1024;
const MAX_CANDIDATES: usize = 1024;

#[derive(Debug)]
pub(super) enum Payload {
    Presentation(UiPresentation),
    ReloadConfig,
    Model(Box<UiModel>),
    Intent(UiIntent),
    Shutdown,
    RequestSnapshot,
    ControlRequest(UiControlRequest),
    ControlResponse(UiControlResponse),
}
pub(super) fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
fn required<T>(v: Option<T>) -> io::Result<T> {
    v.ok_or_else(|| invalid("missing required UI message field"))
}
fn json_to_struct(value: Option<serde_json::Value>) -> io::Result<Option<Struct>> {
    let Some(serde_json::Value::Object(object)) = value else {
        return match value {
            None => Ok(None),
            Some(_) => Err(invalid("UI control payload must be an object")),
        };
    };
    fn convert(value: serde_json::Value) -> io::Result<Value> {
        let kind = match value {
            serde_json::Value::Null => Kind::NullValue(0),
            serde_json::Value::Bool(value) => Kind::BoolValue(value),
            serde_json::Value::Number(value) => Kind::NumberValue(
                value
                    .as_f64()
                    .ok_or_else(|| invalid("UI control payload number is not finite"))?,
            ),
            serde_json::Value::String(value) => Kind::StringValue(value),
            serde_json::Value::Array(values) => Kind::ListValue(ListValue {
                values: values.into_iter().map(convert).collect::<io::Result<_>>()?,
            }),
            serde_json::Value::Object(values) => Kind::StructValue(Struct {
                fields: values
                    .into_iter()
                    .map(|(key, value)| Ok((key, convert(value)?)))
                    .collect::<io::Result<_>>()?,
            }),
        };
        Ok(Value { kind: Some(kind) })
    }
    Ok(Some(Struct {
        fields: object
            .into_iter()
            .map(|(key, value)| Ok((key, convert(value)?)))
            .collect::<io::Result<_>>()?,
    }))
}
fn struct_to_json(value: Option<Struct>) -> io::Result<Option<serde_json::Value>> {
    fn convert(value: Value) -> io::Result<serde_json::Value> {
        match value.kind {
            None => Ok(serde_json::Value::Null),
            Some(Kind::NullValue(_)) => Ok(serde_json::Value::Null),
            Some(Kind::BoolValue(value)) => Ok(value.into()),
            Some(Kind::NumberValue(value)) if value.is_finite() => {
                let value = serde_json::Number::from_f64(value)
                    .ok_or_else(|| invalid("UI control payload number is not finite"))?;
                Ok(value.into())
            }
            Some(Kind::NumberValue(_)) => Err(invalid("UI control payload number is not finite")),
            Some(Kind::StringValue(value)) => Ok(value.into()),
            Some(Kind::ListValue(value)) => Ok(serde_json::Value::Array(
                value
                    .values
                    .into_iter()
                    .map(convert)
                    .collect::<io::Result<_>>()?,
            )),
            Some(Kind::StructValue(value)) => Ok(serde_json::Value::Object(
                value
                    .fields
                    .into_iter()
                    .map(|(key, value)| Ok((key, convert(value)?)))
                    .collect::<io::Result<_>>()?,
            )),
        }
    }
    value
        .map(|value| {
            convert(Value {
                kind: Some(Kind::StructValue(value)),
            })
        })
        .transpose()
}
fn bounded(text: String) -> io::Result<String> {
    if text.len() > MAX_TEXT {
        return Err(invalid("UI text exceeds limit"));
    }
    Ok(text)
}
fn number(v: usize) -> io::Result<u32> {
    v.try_into().map_err(|_| invalid("UI index exceeds u32"))
}
fn offset_to_wire(text: &str, byte: usize) -> io::Result<u32> {
    let prefix = text
        .get(..byte)
        .ok_or_else(|| invalid("invalid UTF-8 text boundary"))?;
    number(prefix.encode_utf16().count())
}
fn offset_from_wire(text: &str, units: u32) -> io::Result<usize> {
    let mut seen = 0;
    for (byte, ch) in text.char_indices() {
        if seen == units {
            return Ok(byte);
        }
        seen += ch.len_utf16() as u32;
        if seen > units {
            return Err(invalid("UTF-16 range splits surrogate pair"));
        }
    }
    if seen == units {
        Ok(text.len())
    } else {
        Err(invalid("text range exceeds text"))
    }
}
fn text_to_wire(t: Text) -> io::Result<wire::Text> {
    let highlight_utf16 = t
        .highlight
        .map(|(start, end)| {
            if start > end {
                return Err(invalid("reversed highlight"));
            }
            Ok(wire::Range {
                start: offset_to_wire(&t.value, start)?,
                end: offset_to_wire(&t.value, end)?,
            })
        })
        .transpose()?;
    Ok(wire::Text {
        cursor_utf16: t.cursor.map(|c| offset_to_wire(&t.value, c)).transpose()?,
        highlight_utf16,
        utf8: bounded(t.value)?,
    })
}
fn text_from_wire(t: wire::Text) -> io::Result<Text> {
    let value = bounded(t.utf8)?;
    let highlight = t
        .highlight_utf16
        .map(|r| {
            if r.start > r.end {
                return Err(invalid("reversed highlight"));
            }
            Ok((
                offset_from_wire(&value, r.start)?,
                offset_from_wire(&value, r.end)?,
            ))
        })
        .transpose()?;
    let cursor = t
        .cursor_utf16
        .map(|c| offset_from_wire(&value, c))
        .transpose()?;
    Ok(Text {
        value,
        highlight,
        cursor,
    })
}
fn path_to_wire(p: Option<PathBuf>) -> io::Result<Option<String>> {
    p.map(|p| {
        p.into_os_string()
            .into_string()
            .map_err(|_| invalid("non-Unicode icon path"))
            .and_then(bounded)
    })
    .transpose()
}
fn rect(r: Rect) -> io::Result<wire::Rect> {
    if ![r.x, r.y, r.width, r.height]
        .into_iter()
        .all(f32::is_finite)
        || r.width < 0.0
        || r.height < 0.0
    {
        return Err(invalid("invalid input rectangle"));
    }
    Ok(wire::Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    })
}
fn snapshot(m: UiModel) -> io::Result<wire::Snapshot> {
    if m.context.candidates.len() > MAX_CANDIDATES {
        return Err(invalid("too many candidates"));
    }
    let c = m.context;
    let context = wire::Context {
        preedit: Some(text_to_wire(c.preedit)?),
        auxiliary: Some(text_to_wire(c.auxiliary)?),
        commit_preview: c.commit_preview.map(bounded).transpose()?,
        auxiliary_kind: match c.auxiliary_kind {
            None => 0,
            Some(AuxiliaryKind::AsciiMode) => 1,
            Some(AuxiliaryKind::FullShape) => 2,
            Some(AuxiliaryKind::Option) => 3,
            Some(AuxiliaryKind::Deploying) => 4,
        },
        candidates: c
            .candidates
            .into_iter()
            .map(|c| {
                Ok(wire::Candidate {
                    label: bounded(c.label)?,
                    text: bounded(c.text)?,
                    comment: bounded(c.comment)?,
                })
            })
            .collect::<io::Result<_>>()?,
        highlighted: number(c.highlighted)?,
        page: number(c.page)?,
        total_pages: number(c.total_pages)?,
    };
    let status = m.status;
    let icons = m.schema_icons;
    let result = wire::Snapshot {
        revision: m.revision,
        context: Some(context),
        status: Some(wire::Status {
            schema_id: bounded(status.schema_id)?,
            schema_name: bounded(status.schema_name)?,
            ascii_mode: status.ascii_mode,
            composing: status.composing,
            disabled: status.disabled,
            full_shape: status.full_shape,
        }),
        schema_icons: Some(wire::SchemaIcons {
            chinese: path_to_wire(icons.chinese)?,
            ascii: path_to_wire(icons.ascii)?,
            full: path_to_wire(icons.full)?,
            half: path_to_wire(icons.half)?,
            generation: icons.generation,
        }),
        input_position: m.input_position.map(rect).transpose()?,
        panel_position: match m.panel_position {
            PanelPosition::Follow => 0,
            PanelPosition::Center => 1,
            PanelPosition::TopLeft => 2,
            PanelPosition::TopCenter => 3,
            PanelPosition::TopRight => 4,
            PanelPosition::BottomLeft => 5,
            PanelPosition::BottomCenter => 6,
            PanelPosition::BottomRight => 7,
        },
        application_executable: m.application.map(|a| bounded(a.executable)).transpose()?,
    };
    Ok(result)
}
fn model(m: wire::Snapshot) -> io::Result<UiModel> {
    let c = required(m.context)?;
    if c.candidates.len() > MAX_CANDIDATES {
        return Err(invalid("too many candidates"));
    }
    if (c.candidates.is_empty() && c.highlighted != 0)
        || (!c.candidates.is_empty() && c.highlighted as usize >= c.candidates.len())
    {
        return Err(invalid("invalid highlighted candidate"));
    }
    let auxiliary_kind = match c.auxiliary_kind {
        0 => None,
        1 => Some(AuxiliaryKind::AsciiMode),
        2 => Some(AuxiliaryKind::FullShape),
        3 => Some(AuxiliaryKind::Option),
        4 => Some(AuxiliaryKind::Deploying),
        _ => return Err(invalid("unknown auxiliary kind")),
    };
    let s = required(m.status)?;
    let icons = required(m.schema_icons)?;
    let path = |p: Option<String>| p.map(|p| bounded(p).map(PathBuf::from)).transpose();
    let input_position = m
        .input_position
        .map(|r| {
            let r = Rect {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
            };
            rect(r)?;
            Ok::<_, io::Error>(r)
        })
        .transpose()?;
    Ok(UiModel {
        revision: m.revision,
        context: InputContext {
            preedit: text_from_wire(required(c.preedit)?)?,
            auxiliary: text_from_wire(required(c.auxiliary)?)?,
            commit_preview: c.commit_preview.map(bounded).transpose()?,
            auxiliary_kind,
            candidates: c
                .candidates
                .into_iter()
                .map(|c| {
                    Ok(Candidate {
                        label: bounded(c.label)?,
                        text: bounded(c.text)?,
                        comment: bounded(c.comment)?,
                    })
                })
                .collect::<io::Result<_>>()?,
            highlighted: c.highlighted as usize,
            page: c.page as usize,
            total_pages: c.total_pages as usize,
        },
        status: InputStatus {
            schema_id: bounded(s.schema_id)?,
            schema_name: bounded(s.schema_name)?,
            ascii_mode: s.ascii_mode,
            composing: s.composing,
            disabled: s.disabled,
            full_shape: s.full_shape,
        },
        schema_icons: SchemaIcons {
            chinese: path(icons.chinese)?,
            ascii: path(icons.ascii)?,
            full: path(icons.full)?,
            half: path(icons.half)?,
            generation: icons.generation,
        },
        input_position,
        panel_position: match m.panel_position {
            0 => PanelPosition::Follow,
            1 => PanelPosition::Center,
            2 => PanelPosition::TopLeft,
            3 => PanelPosition::TopCenter,
            4 => PanelPosition::TopRight,
            5 => PanelPosition::BottomLeft,
            6 => PanelPosition::BottomCenter,
            7 => PanelPosition::BottomRight,
            _ => return Err(invalid("unknown panel position")),
        },
        application: m
            .application_executable
            .map(|executable| bounded(executable).map(|executable| ApplicationInfo { executable }))
            .transpose()?,
    })
}
pub(super) fn frame(payload: Payload, epoch: u64) -> io::Result<wire::Frame> {
    let body = match payload {
        Payload::Model(m) => Body::Snapshot(snapshot(*m)?),
        Payload::Intent(i) => Body::Intent(wire::Intent {
            revision: i.revision,
            action: Some(match i.action {
                UiAction::HighlightCandidate(n) => {
                    wire::intent::Action::HighlightCandidate(number(n)?)
                }
                UiAction::SelectCandidate(n) => wire::intent::Action::SelectCandidate(number(n)?),
                UiAction::ScrollCandidates { down } => {
                    wire::intent::Action::ScrollCandidatesDown(down)
                }
                UiAction::MoveCandidate { down } => wire::intent::Action::MoveCandidateDown(down),
            }),
        }),
        Payload::Presentation(p) => {
            if !p.navigation.is_valid() {
                return Err(invalid("invalid navigation permutation"));
            }
            Body::Presentation(wire::Presentation {
                revision: p.revision,
                navigation: p
                    .navigation
                    .0
                    .into_iter()
                    .map(|k| k.index() as i32)
                    .collect(),
            })
        }
        Payload::ReloadConfig => Body::ReloadConfig(wire::Empty {}),
        Payload::Shutdown => Body::Shutdown(wire::Empty {}),
        Payload::RequestSnapshot => Body::RequestSnapshot(wire::Empty {}),
        Payload::ControlRequest(request) => Body::ControlRequest(wire::ControlRequest {
            request_id: request.request_id,
            action: bounded(request.action)?,
            backend: bounded(request.backend)?,
            payload: json_to_struct(request.payload)?,
        }),
        Payload::ControlResponse(response) => Body::ControlResponse(wire::ControlResponse {
            request_id: response.request_id,
            success: response.success,
            backend: bounded(response.backend)?,
            error: response.error.map(bounded).transpose()?.unwrap_or_default(),
            payload: json_to_struct(response.payload)?,
        }),
    };
    Ok(wire::Frame {
        protocol_version: VERSION,
        connection_epoch: epoch,
        body: Some(body),
    })
}
pub(super) fn payload(frame: wire::Frame) -> io::Result<Payload> {
    Ok(match required(frame.body)? {
        Body::Snapshot(m) => Payload::Model(Box::new(model(m)?)),
        Body::Intent(i) => Payload::Intent(UiIntent {
            revision: i.revision,
            action: match required(i.action)? {
                wire::intent::Action::HighlightCandidate(n) => {
                    UiAction::HighlightCandidate(n as usize)
                }
                wire::intent::Action::SelectCandidate(n) => UiAction::SelectCandidate(n as usize),
                wire::intent::Action::ScrollCandidatesDown(down) => {
                    UiAction::ScrollCandidates { down }
                }
                wire::intent::Action::MoveCandidateDown(down) => UiAction::MoveCandidate { down },
            },
        }),
        Body::Presentation(p) => {
            let mut keys = Vec::new();
            for k in p.navigation {
                keys.push(match k {
                    0 => NavigationKey::Up,
                    1 => NavigationKey::Down,
                    2 => NavigationKey::Left,
                    3 => NavigationKey::Right,
                    _ => return Err(invalid("unknown navigation key")),
                });
            }
            let navigation = NavigationMap(
                keys.try_into()
                    .map_err(|_| invalid("navigation requires four keys"))?,
            );
            if !navigation.is_valid() {
                return Err(invalid("invalid navigation permutation"));
            }
            Payload::Presentation(UiPresentation {
                revision: p.revision,
                navigation,
            })
        }
        Body::ReloadConfig(_) => Payload::ReloadConfig,
        Body::Shutdown(_) => Payload::Shutdown,
        Body::RequestSnapshot(_) => Payload::RequestSnapshot,
        Body::ControlRequest(request) => Payload::ControlRequest(UiControlRequest {
            request_id: request.request_id,
            action: bounded(request.action)?,
            backend: bounded(request.backend)?,
            payload: struct_to_json(request.payload)?,
        }),
        Body::ControlResponse(response) => Payload::ControlResponse(UiControlResponse {
            request_id: response.request_id,
            success: response.success,
            backend: bounded(response.backend)?,
            error: (!response.error.is_empty()).then_some(bounded(response.error)?),
            payload: struct_to_json(response.payload)?,
        }),
        _ => return Err(invalid("unexpected handshake after connection established")),
    })
}
pub(super) fn encode(frame: &wire::Frame, output: &mut Vec<u8>) -> io::Result<()> {
    let len = frame.encoded_len();
    if len == 0
        || len > MAX_FRAME
        || (!matches!(frame.body, Some(Body::Snapshot(_))) && len > MAX_CONTROL)
    {
        return Err(invalid("invalid outgoing frame length"));
    }
    output.clear();
    output.reserve(len + 4);
    output.extend_from_slice(&(len as u32).to_le_bytes());
    frame.encode(output).map_err(invalid)?;
    Ok(())
}
#[derive(Default)]
pub(super) struct Decoder(BytesMut);
impl Decoder {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.0.len() + bytes.len() > MAX_FRAME + 8196 {
            return Err(invalid("receive buffer exceeds limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    pub fn next(&mut self) -> io::Result<Option<wire::Frame>> {
        if self.0.len() < 4 {
            return Ok(None);
        }
        let size = u32::from_le_bytes(self.0[..4].try_into().unwrap()) as usize;
        if size == 0 || size > MAX_FRAME {
            return Err(invalid("invalid IPC length"));
        }
        if self.0.len() < size + 4 {
            return Ok(None);
        }
        self.0.advance(4);
        let data = self.0.split_to(size).freeze();
        let frame = wire::Frame::decode(data).map_err(invalid)?;
        if frame.body.is_none()
            || (!matches!(frame.body, Some(Body::Snapshot(_))) && size > MAX_CONTROL)
        {
            return Err(invalid("missing body or oversized control message"));
        }
        Ok(Some(frame))
    }
    pub fn finish(&self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated IPC frame",
            ))
        }
    }
}

pub(super) fn hello() -> wire::Frame {
    wire::Frame {
        protocol_version: 0,
        connection_epoch: 0,
        body: Some(Body::Hello(wire::Hello {
            min_version: VERSION,
            max_version: VERSION,
            role: wire::Role::Ui as i32,
            supported_capabilities: vec![UI_UTF8],
            required_capabilities: vec![UI_UTF8],
        })),
    }
}
pub(super) fn accept_hello(frame: wire::Frame, epoch: u64) -> io::Result<wire::Frame> {
    if frame.protocol_version != 0 || frame.connection_epoch != 0 {
        return Err(invalid("invalid handshake envelope"));
    }
    let Some(Body::Hello(h)) = frame.body else {
        return Err(invalid("UI Hello required"));
    };
    let rejection = if h.role != wire::Role::Ui as i32 {
        Some(wire::rejected::Code::Role)
    } else if h.min_version > h.max_version || h.min_version > VERSION || h.max_version < VERSION {
        Some(wire::rejected::Code::Version)
    } else if h.supported_capabilities.contains(&0)
        || !h.supported_capabilities.contains(&UI_UTF8)
        || h.required_capabilities.iter().any(|c| *c != UI_UTF8)
    {
        Some(wire::rejected::Code::Capability)
    } else {
        None
    };
    Ok(if let Some(code) = rejection {
        wire::Frame {
            protocol_version: 0,
            connection_epoch: 0,
            body: Some(Body::Rejected(wire::Rejected { code: code as i32 })),
        }
    } else {
        wire::Frame {
            protocol_version: VERSION,
            connection_epoch: epoch,
            body: Some(Body::Welcome(wire::Welcome {
                role: wire::Role::Host as i32,
                capabilities: vec![UI_UTF8],
                max_frame_bytes: MAX_FRAME as u32,
            })),
        }
    })
}
pub(super) fn accept_welcome(frame: wire::Frame) -> io::Result<u64> {
    if let Some(Body::Rejected(r)) = &frame.body {
        return Err(invalid(format!("UI handshake rejected: code {}", r.code)));
    }
    if frame.protocol_version != VERSION || frame.connection_epoch == 0 {
        return Err(invalid("unsupported UI version or epoch"));
    }
    let Some(Body::Welcome(w)) = frame.body else {
        return Err(invalid("host Welcome required"));
    };
    if w.role != wire::Role::Host as i32
        || w.capabilities != [UI_UTF8]
        || w.max_frame_bytes != MAX_FRAME as u32
    {
        return Err(invalid("invalid UI negotiated capabilities or limits"));
    }
    Ok(frame.connection_epoch)
}
pub(super) fn established(frame: wire::Frame, epoch: u64, host: bool) -> io::Result<Payload> {
    if frame.protocol_version != VERSION || frame.connection_epoch != epoch {
        return Err(invalid("stale connection epoch or version"));
    }
    let allowed = matches!(
        (&frame.body, host),
        (
            Some(
                Body::Intent(_)
                    | Body::Presentation(_)
                    | Body::RequestSnapshot(_)
                    | Body::ControlResponse(_)
            ),
            true
        ) | (
            Some(
                Body::Snapshot(_)
                    | Body::ReloadConfig(_)
                    | Body::Shutdown(_)
                    | Body::ControlRequest(_)
            ),
            false
        )
    );
    if !allowed {
        return Err(invalid("message forbidden for this UI role"));
    }
    payload(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negotiates_capabilities_and_rejects_stale_or_wrong_direction() {
        let welcome = accept_hello(hello(), 7).unwrap();
        assert_eq!(accept_welcome(welcome).unwrap(), 7);
        let mut optional = hello();
        let Some(Body::Hello(h)) = &mut optional.body else {
            panic!()
        };
        h.supported_capabilities.push(99);
        assert_eq!(
            accept_welcome(accept_hello(optional, 8).unwrap()).unwrap(),
            8
        );
        for kind in 0..3 {
            let mut unsupported = hello();
            let Some(Body::Hello(h)) = &mut unsupported.body else {
                panic!()
            };
            match kind {
                0 => h.min_version = 2,
                1 => h.required_capabilities.push(99),
                _ => h.role = wire::Role::Host as i32,
            };
            let reply = accept_hello(unsupported, 7).unwrap();
            assert!(matches!(reply.body, Some(Body::Rejected(_))));
            assert!(accept_welcome(reply).is_err());
        }
        assert!(established(frame(Payload::Shutdown, 6).unwrap(), 7, false).is_err());
        assert!(established(frame(Payload::Shutdown, 7).unwrap(), 7, true).is_err());
        assert!(established(hello(), 7, true).is_err());
    }
    #[test]
    fn published_hello_fixture_and_unknown_field_compatibility() {
        // Literal body bytes pin the v1 handshake tags and capability semantics.
        let fixture = [
            0x52, 0x0c, 0x08, 0x01, 0x10, 0x01, 0x18, 0x02, 0x22, 0x01, 0x01, 0x2a, 0x01, 0x01,
        ];
        assert_eq!(hello().encode_to_vec(), fixture);
        let mut extended = fixture.to_vec();
        extended.extend_from_slice(&[0xa0, 0x06, 0x01]); // unknown tag 100
        let historical = wire::Frame::decode(extended.as_slice()).unwrap();
        assert_eq!(historical, hello());
        assert_eq!(
            accept_welcome(accept_hello(historical, 9).unwrap()).unwrap(),
            9
        );
    }
    #[test]
    fn unicode_model_and_all_actions_roundtrip() {
        let mut m = UiModel::default();
        m.revision = 123;
        m.context.preedit = Text {
            value: "中𠀀a".into(),
            highlight: Some((3, 7)),
            cursor: Some(7),
        };
        m.context.candidates = vec![Candidate {
            label: "1".into(),
            text: "候选𠀀".into(),
            comment: "注".into(),
        }];
        m.schema_icons.chinese = Some(PathBuf::from(r"C:\中.ico"));
        let f = frame(Payload::Model(Box::new(m.clone())), 7).unwrap();
        let Some(Body::Snapshot(s)) = &f.body else {
            panic!()
        };
        assert_eq!(
            s.context
                .as_ref()
                .unwrap()
                .preedit
                .as_ref()
                .unwrap()
                .cursor_utf16,
            Some(3)
        );
        let Payload::Model(actual) = payload(f).unwrap() else {
            panic!()
        };
        assert_eq!(*actual, m);
        for action in [
            UiAction::HighlightCandidate(0),
            UiAction::SelectCandidate(0),
            UiAction::ScrollCandidates { down: false },
            UiAction::MoveCandidate { down: true },
        ] {
            let intent = UiIntent {
                revision: 123,
                action,
            };
            let Payload::Intent(result) =
                payload(frame(Payload::Intent(intent.clone()), 7).unwrap()).unwrap()
            else {
                panic!()
            };
            assert_eq!(result, intent);
        }
    }

    #[test]
    fn backend_catalog_roundtrips_without_a_ui_runtime() {
        use crate::protocol::view::BackendEntry;
        let entries = vec![
            BackendEntry {
                id: "thirdparty.layout".into(),
                name: "自定义后端".into(),
                available: true,
                error: None,
            },
            BackendEntry {
                id: "thirdparty.unavailable".into(),
                name: "Unavailable backend".into(),
                available: false,
                error: Some("renderer unavailable".into()),
            },
        ];
        let response = UiControlResponse {
            request_id: 2,
            success: true,
            backend: "thirdparty.layout".into(),
            error: None,
            payload: Some(serde_json::json!({ "entries": entries })),
        };
        let Payload::ControlResponse(actual) =
            payload(frame(Payload::ControlResponse(response), 7).unwrap()).unwrap()
        else {
            panic!()
        };
        let decoded: Vec<BackendEntry> =
            serde_json::from_value(actual.payload.unwrap()["entries"].clone()).unwrap();
        assert_eq!(decoded, entries);
    }

    #[test]
    fn control_requests_and_responses_roundtrip_in_both_directions() {
        let request = UiControlRequest {
            request_id: 7,
            action: "apply_settings".into(),
            backend: "win10".into(),
            payload: Some(serde_json::json!({"font_point": 18.0})),
        };
        let Payload::ControlRequest(actual) =
            payload(frame(Payload::ControlRequest(request.clone()), 7).unwrap()).unwrap()
        else {
            panic!()
        };
        assert_eq!(actual, request);

        let response = UiControlResponse {
            request_id: 7,
            success: false,
            backend: "win10".into(),
            error: Some("invalid setting".into()),
            payload: None,
        };
        let Payload::ControlResponse(actual) =
            payload(frame(Payload::ControlResponse(response.clone()), 7).unwrap()).unwrap()
        else {
            panic!()
        };
        assert_eq!(actual, response);
        assert!(
            established(
                frame(Payload::ControlRequest(request.clone()), 7).unwrap(),
                7,
                false
            )
            .is_ok()
        );
        assert!(
            established(
                frame(Payload::ControlResponse(response), 7).unwrap(),
                7,
                true
            )
            .is_ok()
        );
        assert!(
            frame(
                Payload::ControlRequest(UiControlRequest {
                    payload: Some(serde_json::json!("not an object")),
                    ..request
                }),
                7
            )
            .is_err()
        );
    }
    #[test]
    fn rejects_bad_ranges_enums_and_missing_actions() {
        assert!(
            text_from_wire(wire::Text {
                utf8: "𠀀".into(),
                cursor_utf16: Some(1),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            text_to_wire(Text {
                value: "中".into(),
                cursor: Some(1),
                ..Default::default()
            })
            .is_err()
        );
        let mut m = snapshot(UiModel::default()).unwrap();
        m.panel_position = 999;
        assert!(model(m).is_err());
        assert!(
            payload(wire::Frame {
                body: Some(Body::Intent(wire::Intent::default())),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            payload(wire::Frame {
                body: Some(Body::Presentation(wire::Presentation {
                    revision: 0,
                    navigation: vec![0, 0, 1, 2]
                })),
                ..Default::default()
            })
            .is_err()
        );
    }
    #[test]
    fn fragmented_multiple_frames_lengths_and_truncated_eof() {
        let mut bytes = Vec::new();
        encode(&frame(Payload::Shutdown, 7).unwrap(), &mut bytes).unwrap();
        let mut decoder = Decoder::default();
        for byte in &bytes[..bytes.len() - 1] {
            decoder.push(&[*byte]).unwrap();
            assert!(decoder.next().unwrap().is_none());
        }
        assert!(decoder.finish().is_err());
        decoder.push(&bytes[bytes.len() - 1..]).unwrap();
        assert!(decoder.next().unwrap().is_some());
        decoder.finish().unwrap();
        let twice = [bytes.clone(), bytes].concat();
        decoder.push(&twice).unwrap();
        assert!(decoder.next().unwrap().is_some());
        assert!(decoder.next().unwrap().is_some());
        assert!(decoder.next().unwrap().is_none());
        for n in [0, MAX_FRAME as u32 + 1, u32::MAX] {
            let mut d = Decoder::default();
            d.push(&n.to_le_bytes()).unwrap();
            assert!(d.next().is_err());
        }
    }
}
