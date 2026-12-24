//! Platform-independent state exchanged between the host, engine and UI.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub value: String,
    /// UTF-8 byte offsets; renderers may map these to their native text ranges.
    pub highlight: Option<(usize, usize)>,
    pub cursor: Option<usize>,
}

impl Text {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// 引擎 adapter 提供的选择键/序号，不包含 UI 的 label_format 装饰。
    pub label: String,
    pub text: String,
    pub comment: String,
}

/// Meaning of a transient message, independent of the schema's localized label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuxiliaryKind {
    AsciiMode,
    FullShape,
    Option,
    Deploying,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputContext {
    pub preedit: Text,
    /// Engine-provided commit preview; views choose whether/how to display it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_preview: Option<String>,
    pub auxiliary: Text,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auxiliary_kind: Option<AuxiliaryKind>,
    pub candidates: Vec<Candidate>,
    /// Zero-based index in `candidates`.
    pub highlighted: usize,
    pub page: usize,
    /// Known page count on the last page; zero means the end is not yet known.
    pub total_pages: usize,
}

impl InputContext {
    pub fn is_empty(&self) -> bool {
        self.preedit.value.is_empty()
            && self.auxiliary.value.is_empty()
            && self.candidates.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputStatus {
    pub schema_id: String,
    pub schema_name: String,
    pub ascii_mode: bool,
    pub composing: bool,
    pub disabled: bool,
    pub full_shape: bool,
}

/// Resources declared by the active Rime schema. No backend styling or handles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaIcons {
    pub chinese: Option<PathBuf>,
    pub ascii: Option<PathBuf>,
    pub full: Option<PathBuf>,
    pub half: Option<PathBuf>,
    /// Changes on schema switch or redeployment, even for unchanged file names.
    pub generation: u64,
}

/// Snapshot consumed by views and suitable for transport to a separate UI
/// process. It contains no renderer-specific layout or drawing commands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiModel {
    /// Generic window alignment preference; renderers resolve actual dimensions.
    #[serde(default)]
    pub panel_position: PanelPosition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<super::application::ApplicationInfo>,
    pub context: InputContext,
    pub status: InputStatus,
    #[serde(default)]
    pub schema_icons: SchemaIcons,
    /// 输入锚点的物理屏幕坐标；backend 自行决定候选窗的位置与布局。
    /// 非零高度表示文字游标，零高度表示滑鼠等点状锚点。
    pub input_position: Option<Rect>,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelPosition {
    #[default]
    Follow,
    Center,
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}
