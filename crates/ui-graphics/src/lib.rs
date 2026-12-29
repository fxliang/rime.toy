//! Platform-neutral rendering contract.
//!
//! Backends produce logical scenes and handle semantic pointer behavior.
//! Renderers own windows, text shaping, platform resources and pixels.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
        alpha: 0,
    };
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontFaceSpec {
    pub family: String,
    pub first: u32,
    pub last: u32,
    pub weight: Option<u16>,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub oblique: bool,
    pub stretch: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Leading,
    Center,
    Trailing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontSpec {
    pub family: String,
    pub point_size: f32,
    pub weight: u16,
    pub italic: bool,
    /// Ordered codepoint-range fallbacks. Empty means use `family` only.
    #[serde(default)]
    pub faces: Vec<FontFaceSpec>,
    #[serde(default)]
    pub align: TextAlign,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: "Segoe UI".into(),
            point_size: 12.0,
            weight: 400,
            italic: false,
            faces: Vec::new(),
            align: TextAlign::Leading,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLineSpacing {
    pub height: f32,
    pub baseline: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextCaret {
    pub position: u32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum TextWrapMode {
    #[default]
    None,
    Character(f32),
    WholeWord(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextFlowSpec {
    pub vertical: bool,
    pub left_to_right: bool,
    pub wrap: TextWrapMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SceneNode {
    /// Rounded corners in clockwise order: top-left, top-right, bottom-right,
    /// bottom-left. Only FillRect, StrokeRect and Shadow children are accepted.
    RoundedCorners {
        corners: [bool; 4],
        child: Box<SceneNode>,
    },
    FillRect {
        rect: Rect,
        color: Color,
        corner_radius: f32,
    },
    StrokeLine {
        start: (f32, f32),
        end: (f32, f32),
        color: Color,
        width: f32,
    },
    StrokeRect {
        rect: Rect,
        color: Color,
        width: f32,
        corner_radius: f32,
    },
    Shadow {
        rect: Rect,
        color: Color,
        blur: f32,
        offset: (f32, f32),
        corner_radius: f32,
    },
    Text {
        rect: Rect,
        text: String,
        font: FontSpec,
        color: Color,
        #[serde(default)]
        flow: TextFlowSpec,
        #[serde(default)]
        line_spacing: Option<TextLineSpacing>,
        #[serde(default)]
        caret: Option<TextCaret>,
    },
    Image {
        rect: Rect,
        /// Opaque key registered by the shell. Never an arbitrary file path.
        resource: String,
        opacity: f32,
    },
    Clip {
        rect: Rect,
        children: Vec<SceneNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HitRegion {
    pub id: String,
    pub rect: Rect,
}

/// Shell-registered icon data. Keys and resource selection belong to callers;
/// the renderer only decodes the chosen file or its embedded fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconResource {
    pub path: Option<std::path::PathBuf>,
    pub fallback: &'static [u8],
    /// Opaque caller-owned version, including replacements at the same path.
    pub revision: u64,
}

/// Optional system-composited panel material. `RenderScene::background` is its
/// opaque fallback; renderers must advertise support rather than ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum BackgroundMaterial {
    Acrylic {
        tint: Color,
        tint_opacity: f32,
        luminosity_opacity: f32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderScene {
    pub size: Size,
    pub background: Color,
    #[serde(default)]
    pub background_material: Option<BackgroundMaterial>,
    #[serde(default)]
    pub nodes: Vec<SceneNode>,
    #[serde(default)]
    pub hit_regions: Vec<HitRegion>,
}

impl RenderScene {
    /// Reject malformed geometry before a platform renderer receives it.
    pub fn validate(&self, capabilities: RendererCapabilities) -> Result<(), &'static str> {
        if self.size.width > 0.0
            && self.size.height > 0.0
            && self.background.alpha != 255
            && !capabilities.transparent_surfaces
        {
            return Err("renderer cannot represent transparent surfaces");
        }
        if let Some(BackgroundMaterial::Acrylic {
            tint_opacity,
            luminosity_opacity,
            ..
        }) = self.background_material
        {
            if !capabilities.acrylic_background {
                return Err("renderer cannot represent acrylic background");
            }
            if !tint_opacity.is_finite()
                || !(0.0..=1.0).contains(&tint_opacity)
                || !luminosity_opacity.is_finite()
                || !(0.0..=1.0).contains(&luminosity_opacity)
                || self.background.alpha != 255
            {
                return Err("scene has invalid acrylic background or nonopaque fallback");
            }
        }
        if !self.size.width.is_finite()
            || !self.size.height.is_finite()
            || self.size.width < 0.0
            || self.size.height < 0.0
        {
            return Err("scene has invalid size");
        }
        fn node(value: &SceneNode, capabilities: RendererCapabilities) -> Result<(), &'static str> {
            let valid_rect = |rect: &Rect| {
                rect.x.is_finite()
                    && rect.y.is_finite()
                    && rect.width.is_finite()
                    && rect.height.is_finite()
                    && rect.width >= 0.0
                    && rect.height >= 0.0
            };
            match value {
                SceneNode::RoundedCorners { child, .. } => {
                    if !capabilities.per_corner_rounding
                        || !matches!(
                            child.as_ref(),
                            SceneNode::FillRect { .. }
                                | SceneNode::StrokeRect { .. }
                                | SceneNode::Shadow { .. }
                        )
                    {
                        return Err("renderer cannot represent per-corner rectangle");
                    }
                    node(child, capabilities)?;
                }
                SceneNode::FillRect {
                    rect,
                    corner_radius,
                    ..
                }
                | SceneNode::StrokeRect {
                    rect,
                    corner_radius,
                    ..
                } => {
                    if !valid_rect(rect) || !corner_radius.is_finite() || *corner_radius < 0.0 {
                        return Err("scene has invalid rectangle");
                    }
                    if let SceneNode::StrokeRect { width, .. } = value
                        && (!width.is_finite() || *width < 0.0)
                    {
                        return Err("scene has invalid stroke width");
                    }
                }
                SceneNode::StrokeLine {
                    start, end, width, ..
                } => {
                    if !start.0.is_finite()
                        || !start.1.is_finite()
                        || !end.0.is_finite()
                        || !end.1.is_finite()
                        || !width.is_finite()
                        || *width < 0.0
                    {
                        return Err("scene has invalid line");
                    }
                }
                SceneNode::Shadow {
                    rect,
                    blur,
                    offset,
                    corner_radius,
                    ..
                } => {
                    if !capabilities.shadows
                        || !valid_rect(rect)
                        || !blur.is_finite()
                        || *blur < 0.0
                        || !offset.0.is_finite()
                        || !offset.1.is_finite()
                        || !corner_radius.is_finite()
                        || *corner_radius < 0.0
                    {
                        return Err("renderer cannot represent scene shadow");
                    }
                }
                SceneNode::Text {
                    rect,
                    font,
                    text,
                    flow,
                    line_spacing,
                    caret,
                    ..
                } => {
                    if !valid_rect(rect)
                        || font.family.trim().is_empty()
                        || !font.point_size.is_finite()
                        || font.point_size <= 0.0
                        || font.family.len() > 256
                        || font.faces.len() > 64
                        || !(1..=999).contains(&font.weight)
                        || font.family.contains('\0')
                        || (!font.faces.is_empty() && !capabilities.custom_font_fallback)
                        || (line_spacing.is_some() && !capabilities.explicit_line_spacing)
                        || caret.is_some_and(|caret| {
                            caret.position as usize > text.encode_utf16().count()
                        })
                        || (flow.vertical && !capabilities.vertical_text)
                        || (flow.wrap != TextWrapMode::None && !capabilities.text_wrapping)
                        || match flow.wrap {
                            TextWrapMode::None => false,
                            TextWrapMode::Character(limit) | TextWrapMode::WholeWord(limit) => {
                                !limit.is_finite() || limit <= 0.0
                            }
                        }
                        || line_spacing.is_some_and(|spacing| {
                            !spacing.height.is_finite()
                                || spacing.height <= 0.0
                                || !spacing.baseline.is_finite()
                                || spacing.baseline < 0.0
                        })
                        || font.faces.iter().any(|face| {
                            face.family.trim().is_empty()
                                || face.family.contains('\0')
                                || face.first > face.last
                                || face.last > 0x10ffff
                                || face
                                    .weight
                                    .is_some_and(|weight| !(1..=999).contains(&weight))
                                || face
                                    .stretch
                                    .is_some_and(|stretch| !(1..=9).contains(&stretch))
                        })
                        || text.len() > 1024 * 1024
                    {
                        return Err("scene has invalid text");
                    }
                }
                SceneNode::Image {
                    rect,
                    resource,
                    opacity,
                } => {
                    if !capabilities.images
                        || !valid_rect(rect)
                        || !opacity.is_finite()
                        || !(0.0..=1.0).contains(opacity)
                    {
                        return Err("renderer cannot represent scene image");
                    }
                    if resource.trim().is_empty() {
                        return Err("scene image has no resource");
                    }
                }
                SceneNode::Clip { rect, children } => {
                    if !capabilities.clipping || !valid_rect(rect) {
                        return Err("scene has invalid clip");
                    }
                    for child in children {
                        node(child, capabilities)?;
                    }
                }
            }
            Ok(())
        }
        fn bounded(
            nodes: &[SceneNode],
            depth: usize,
            remaining: &mut usize,
            capabilities: RendererCapabilities,
        ) -> Result<(), &'static str> {
            if depth > 8 {
                return Err("scene clip nesting exceeds limit");
            }
            for value in nodes {
                *remaining = remaining
                    .checked_sub(1)
                    .ok_or("scene node count exceeded")?;
                // Validate children here with an explicit depth budget.
                if let SceneNode::Clip { rect, children } = value {
                    if !capabilities.clipping
                        || ![rect.x, rect.y, rect.width, rect.height]
                            .iter()
                            .all(|v| v.is_finite())
                        || rect.width < 0.0
                        || rect.height < 0.0
                    {
                        return Err("scene has invalid clip");
                    }
                    bounded(children, depth + 1, remaining, capabilities)?;
                } else {
                    if matches!(value, SceneNode::RoundedCorners { .. }) {
                        *remaining = remaining
                            .checked_sub(1)
                            .ok_or("scene node count exceeded")?;
                    }
                    node(value, capabilities)?;
                }
            }
            Ok(())
        }
        bounded(&self.nodes, 0, &mut 2048, capabilities)?;
        if self.hit_regions.len() > 256 {
            return Err("scene hit count exceeded");
        }
        for hit in &self.hit_regions {
            if hit.id.is_empty()
                || !hit.rect.x.is_finite()
                || !hit.rect.y.is_finite()
                || !hit.rect.width.is_finite()
                || !hit.rect.height.is_finite()
                || hit.rect.width < 0.0
                || hit.rect.height < 0.0
            {
                return Err("scene has invalid hit region");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RendererCapabilities {
    #[serde(default)]
    pub per_corner_rounding: bool,
    #[serde(default)]
    pub acrylic_background: bool,
    pub vertical_text: bool,
    pub text_wrapping: bool,
    pub color_fonts: bool,
    pub font_fallback: bool,
    pub shadows: bool,
    pub images: bool,
    pub clipping: bool,
    #[serde(default)]
    pub transparent_surfaces: bool,
    #[serde(default)]
    pub explicit_line_spacing: bool,
    #[serde(default)]
    pub custom_font_fallback: bool,
}

/// The single layout request used for measurement and scene text parameters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextLayoutRequest {
    pub text: String,
    #[serde(default)]
    pub font: FontSpec,
    #[serde(default)]
    pub max_width: Option<f32>,
    #[serde(default)]
    pub flow: TextFlowSpec,
    #[serde(default)]
    pub line_spacing: Option<TextLineSpacing>,
}

impl TextLayoutRequest {
    pub fn validate(&self, capabilities: RendererCapabilities) -> Result<(), &'static str> {
        if self
            .max_width
            .is_some_and(|v| !v.is_finite() || v <= 0.0 || v > 65536.0)
            || self.text.len() > 65536
            || self.font.faces.len() > 64
            || self.font.point_size > 256.0
            || self
                .line_spacing
                .is_some_and(|spacing| spacing.height > 65536.0)
            || match self.flow.wrap {
                TextWrapMode::None => false,
                TextWrapMode::Character(value) | TextWrapMode::WholeWord(value) => value > 65536.0,
            }
        {
            return Err("invalid text measurement request");
        }
        RenderScene {
            nodes: vec![SceneNode::Text {
                rect: Rect {
                    width: 1.0,
                    height: 1.0,
                    ..Default::default()
                },
                text: self.text.clone(),
                font: self.font.clone(),
                color: Color::TRANSPARENT,
                flow: self.flow,
                line_spacing: self.line_spacing,
                caret: None,
            }],
            ..Default::default()
        }
        .validate(capabilities)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AntialiasMode {
    #[default]
    Default,
    ClearType,
    Grayscale,
    Aliased,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerStyle {
    #[default]
    Circular,
    /// Cubic corners with a 0.382-radius control inset, matching WeaselUI.
    Legacy,
    Continuous,
}

/// Renderer-independent window presentation request. Backends provide logical
/// intent and anchor geometry; the renderer owns monitor/DPI/window mechanics.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceId {
    #[default]
    Main,
    /// Opaque backend-local identity; renderers attach no UI role to this ID.
    Custom(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceCapabilities {
    pub max_surfaces: usize,
    pub explicit_origin: bool,
}

impl Default for SurfaceCapabilities {
    fn default() -> Self {
        Self {
            max_surfaces: 1,
            explicit_origin: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSurface {
    pub id: SurfaceId,
    pub scene: RenderScene,
    #[serde(default)]
    pub presentation: RenderPresentation,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneOutput {
    pub surfaces: Vec<RenderSurface>,
}

impl SceneOutput {
    /// Limits for external scene producers in addition to renderer capabilities.
    pub fn validate(
        &self,
        capabilities: RendererCapabilities,
        surfaces: SurfaceCapabilities,
    ) -> Result<(), &'static str> {
        validate_surfaces(&self.surfaces, capabilities, surfaces)?;
        fn rect(rect: &Rect) -> bool {
            [rect.x, rect.y, rect.width, rect.height]
                .iter()
                .all(|value| value.is_finite() && value.abs() <= 65536.0)
        }
        fn bounded(nodes: &[SceneNode]) -> bool {
            nodes.iter().all(|node| match node {
                SceneNode::RoundedCorners { child, .. } => bounded(std::slice::from_ref(child)),
                SceneNode::FillRect {
                    rect: bounds,
                    corner_radius,
                    ..
                } => rect(bounds) && *corner_radius <= 65536.0,
                SceneNode::StrokeRect {
                    rect: bounds,
                    corner_radius,
                    width,
                    ..
                } => rect(bounds) && *corner_radius <= 65536.0 && *width <= 65536.0,
                SceneNode::StrokeLine {
                    start, end, width, ..
                } => [start.0, start.1, end.0, end.1, *width]
                    .iter()
                    .all(|v| v.abs() <= 65536.0),
                SceneNode::Shadow {
                    rect: bounds,
                    blur,
                    offset,
                    corner_radius,
                    ..
                } => {
                    rect(bounds)
                        && *blur <= 256.0
                        && offset.0.abs() <= 65536.0
                        && offset.1.abs() <= 65536.0
                        && *corner_radius <= 65536.0
                }
                SceneNode::Text {
                    rect: bounds,
                    text,
                    font,
                    flow,
                    line_spacing,
                    ..
                } => {
                    rect(bounds)
                        && text.len() <= 65536
                        && font.point_size <= 256.0
                        && match flow.wrap {
                            TextWrapMode::None => true,
                            TextWrapMode::Character(v) | TextWrapMode::WholeWord(v) => v <= 65536.0,
                        }
                        && line_spacing.is_none_or(|spacing| spacing.height <= 65536.0)
                }
                SceneNode::Image { rect: bounds, .. } => rect(bounds),
                SceneNode::Clip {
                    rect: bounds,
                    children,
                } => rect(bounds) && bounded(children),
            })
        }
        let mut total_area = 0.0;
        for surface in &self.surfaces {
            let area = surface.presentation.scale.unwrap_or(1.0).powi(2)
                * surface.scene.size.width
                * surface.scene.size.height;
            total_area += area;
            if surface.scene.size.width > 8192.0
                || surface.scene.size.height > 8192.0
                || area > 16_777_216.0
                || total_area > 33_554_432.0
            {
                return Err("external surface exceeds size budget");
            }
            if !rect(&surface.presentation.input_position)
                || !bounded(&surface.scene.nodes)
                || !surface.scene.hit_regions.iter().all(|hit| rect(&hit.rect))
            {
                return Err("external scene exceeds geometry or text budget");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowEnvironment {
    pub scale: f32,
    pub anchor: Rect,
    pub work_area: Rect,
}

pub trait PlatformServices {
    fn environment(&self, reference: Option<Rect>) -> Result<WindowEnvironment, String>;
}

pub fn validate_surfaces(
    surfaces: &[RenderSurface],
    capabilities: RendererCapabilities,
    surface_capabilities: SurfaceCapabilities,
) -> Result<(), &'static str> {
    if surfaces.len() > surface_capabilities.max_surfaces.min(8) {
        return Err("renderer surface count exceeded");
    }
    let mut ids = std::collections::HashSet::new();
    fn count(nodes: &[SceneNode]) -> usize {
        nodes
            .iter()
            .map(|node| {
                1 + match node {
                    SceneNode::Clip { children, .. } => count(children),
                    SceneNode::RoundedCorners { .. } => 1,
                    _ => 0,
                }
            })
            .sum()
    }
    let mut total_nodes = 0;
    let mut total_hits = 0;
    for surface in surfaces {
        if !ids.insert(surface.id) {
            return Err("duplicate surface ID");
        }
        if surface_capabilities.max_surfaces == 1 && surface.id != SurfaceId::Main {
            return Err("renderer cannot represent additional surfaces");
        }
        if surface.presentation.explicit_origin.is_some() && !surface_capabilities.explicit_origin {
            return Err("renderer cannot represent explicit surface origins");
        }
        if surface.presentation.size != (surface.scene.size.width, surface.scene.size.height) {
            return Err("surface presentation size differs from scene");
        }
        if surface
            .presentation
            .scale
            .is_some_and(|v| !v.is_finite() || v <= 0.0 || v > 8.0)
        {
            return Err("invalid surface scale");
        }
        surface.scene.validate(capabilities)?;
        total_nodes += count(&surface.scene.nodes);
        total_hits += surface.scene.hit_regions.len();
        if total_nodes > 2048 || total_hits > 256 {
            return Err("surface node/hit budget exceeded");
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RenderPresentation {
    pub size: (f32, f32),
    pub input_position: Rect,
    pub panel_position: PanelPosition,
    pub placement_above: Option<bool>,
    pub fullscreen: bool,
    pub antialias_mode: AntialiasMode,
    pub corner_style: CornerStyle,
    /// Physical screen pixels computed by the backend, used by multi-window
    /// styles. `None` lets the renderer place the window from the anchor.
    #[serde(default)]
    pub explicit_origin: Option<(i32, i32)>,
    /// Explicit DIP scale for a backend-positioned surface. Otherwise use anchor monitor DPI.
    #[serde(default)]
    pub scale: Option<f32>,
}

/// Renderer supplied by the UI shell. No backend receives a window handle or
/// platform graphics object through this interface.
pub trait UiRenderer {
    type Error;

    fn capabilities(&self) -> RendererCapabilities;
    fn surface_capabilities(&self) -> SurfaceCapabilities {
        SurfaceCapabilities::default()
    }
    fn surface_ids(&self) -> Vec<SurfaceId> {
        vec![SurfaceId::Main]
    }
    fn retain_surfaces(&mut self, visible: &[SurfaceId]) -> Result<(), Self::Error> {
        for id in self.surface_ids() {
            if !visible.contains(&id) {
                self.hide(id)?;
            }
        }
        Ok(())
    }
    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, Self::Error>;
    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: RenderPresentation,
    ) -> Result<(), Self::Error>;
    /// Synchronize a locally changed scene and presentation. Implementations
    /// may skip unchanged window operations, but must honor new surfaces/geometry.
    fn repaint(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: RenderPresentation,
    ) -> Result<(), Self::Error> {
        self.present(surface, scene, presentation)
    }
    /// Hide one surface while keeping renderer resources for reuse.
    fn hide(&mut self, _surface: SurfaceId) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Read-only services for custom layouts. The shell owns resources and presents
/// scenes after backend execution has completed.
pub trait RendererServices {
    fn capabilities(&self) -> Result<RendererCapabilities, String>;
    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, String>;
    fn surface_capabilities(&self) -> Result<SurfaceCapabilities, String> {
        Ok(SurfaceCapabilities::default())
    }
}

/// This adapter does not extend the lifetime of shell-owned resources.
pub struct RendererServiceAdapter<R>(std::rc::Weak<std::cell::RefCell<R>>);

impl<R> RendererServiceAdapter<R> {
    pub fn new(renderer: &std::rc::Rc<std::cell::RefCell<R>>) -> Self {
        Self(std::rc::Rc::downgrade(renderer))
    }
}

impl<R: UiRenderer> RendererServices for RendererServiceAdapter<R>
where
    R::Error: std::fmt::Display,
{
    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, String> {
        let renderer = self.0.upgrade().ok_or("renderer unavailable")?;
        let renderer = renderer.try_borrow().map_err(|_| "renderer is busy")?;
        request
            .validate(renderer.capabilities())
            .map_err(str::to_owned)?;
        renderer
            .measure_layout(request)
            .map_err(|error| error.to_string())
    }
    fn surface_capabilities(&self) -> Result<SurfaceCapabilities, String> {
        let renderer = self.0.upgrade().ok_or("renderer unavailable")?;
        let renderer = renderer.try_borrow().map_err(|_| "renderer is busy")?;
        Ok(renderer.surface_capabilities())
    }

    fn capabilities(&self) -> Result<RendererCapabilities, String> {
        let renderer = self.0.upgrade().ok_or("renderer unavailable")?;
        let renderer = renderer.try_borrow().map_err(|_| "renderer is busy")?;
        Ok(renderer.capabilities())
    }
}

#[derive(Default)]
pub struct RecordingRenderer {
    pub scenes: Vec<RenderScene>,
    pub surfaces: Vec<(SurfaceId, RenderPresentation)>,
}

impl UiRenderer for RecordingRenderer {
    type Error = std::convert::Infallible;
    fn surface_capabilities(&self) -> SurfaceCapabilities {
        SurfaceCapabilities {
            max_surfaces: 8,
            explicit_origin: true,
        }
    }

    fn capabilities(&self) -> RendererCapabilities {
        RendererCapabilities {
            per_corner_rounding: true,
            acrylic_background: true,
            vertical_text: true,
            text_wrapping: true,
            color_fonts: true,
            font_fallback: true,
            shadows: true,
            images: true,
            clipping: true,
            transparent_surfaces: true,
            explicit_line_spacing: true,
            custom_font_fallback: true,
        }
    }

    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, Self::Error> {
        let mut metrics = TextMetrics {
            width: request.text.chars().count() as f32 * request.font.point_size * 0.6,
            height: request.font.point_size,
            baseline: request.font.point_size * 0.8,
        };
        if let Some(spacing) = request.line_spacing {
            metrics.height = spacing.height;
            metrics.baseline = spacing.baseline;
        }
        Ok(metrics)
    }

    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: RenderPresentation,
    ) -> Result<(), Self::Error> {
        self.scenes.push(scene.clone());
        self.surfaces.push((surface, presentation));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_corner_nodes_require_capability_primitive_child_and_full_budget() {
        let node = SceneNode::RoundedCorners {
            corners: [true, false, false, true],
            child: Box::new(SceneNode::FillRect {
                rect: Rect::default(),
                color: Color::TRANSPARENT,
                corner_radius: 4.0,
            }),
        };
        let mut scene = RenderScene {
            nodes: vec![node.clone()],
            ..Default::default()
        };
        let caps = RecordingRenderer::default().capabilities();
        assert!(scene.validate(caps).is_ok());
        assert!(
            scene
                .validate(RendererCapabilities {
                    per_corner_rounding: false,
                    ..caps
                })
                .is_err()
        );
        scene.nodes = vec![SceneNode::RoundedCorners {
            corners: [true; 4],
            child: Box::new(node.clone()),
        }];
        assert!(scene.validate(caps).is_err());
        scene.nodes = vec![node.clone(); 1024];
        assert!(scene.validate(caps).is_ok());
        scene.nodes.push(node);
        assert!(scene.validate(caps).is_err());
    }

    #[test]
    fn external_scenes_bound_physical_area_geometry_and_text_across_surfaces() {
        let renderer = RecordingRenderer::default();
        let check = |output: &SceneOutput| {
            output.validate(
                renderer.capabilities(),
                SurfaceCapabilities {
                    max_surfaces: 8,
                    explicit_origin: true,
                },
            )
        };
        let surface = |id| RenderSurface {
            id: SurfaceId::Custom(id),
            scene: RenderScene {
                size: Size {
                    width: 2048.0,
                    height: 2048.0,
                },
                ..Default::default()
            },
            presentation: RenderPresentation {
                size: (2048.0, 2048.0),
                scale: Some(2.0),
                ..Default::default()
            },
        };
        let mut output = SceneOutput {
            surfaces: vec![surface(1), surface(2)],
        };
        assert!(check(&output).is_ok());
        output.surfaces.push(surface(3));
        assert!(check(&output).is_err());
        output.surfaces.truncate(1);
        output.surfaces[0].presentation.scale = Some(2.5);
        assert!(check(&output).is_err());
        output.surfaces[0].presentation.scale = Some(1.0);
        output.surfaces[0].scene.nodes.push(SceneNode::Clip {
            rect: Rect {
                width: 10.0,
                height: 10.0,
                ..Default::default()
            },
            children: vec![SceneNode::Text {
                rect: Rect {
                    width: 10.0,
                    height: 10.0,
                    ..Default::default()
                },
                text: "A".into(),
                font: FontSpec {
                    point_size: 1e20,
                    ..Default::default()
                },
                color: Color::TRANSPARENT,
                flow: Default::default(),
                line_spacing: None,
                caret: None,
            }],
        });
        assert!(check(&output).is_err());
        output.surfaces[0].scene.nodes.clear();
        output.surfaces[0].presentation.input_position.x = f32::INFINITY;
        assert!(check(&output).is_err());
        let mut request = TextLayoutRequest {
            text: "A".into(),
            ..Default::default()
        };
        request.font.point_size = 1e20;
        assert!(request.validate(renderer.capabilities()).is_err());
        request.font.point_size = 12.0;
        request.flow.wrap = TextWrapMode::Character(1e20);
        assert!(request.validate(renderer.capabilities()).is_err());
    }

    #[test]
    fn custom_services_preserve_requests_without_owning_the_renderer() {
        use std::{cell::RefCell, rc::Rc};
        let renderer = Rc::new(RefCell::new(RecordingRenderer::default()));
        let services = RendererServiceAdapter::new(&renderer);
        let request = TextLayoutRequest {
            text: "abc".into(),
            font: FontSpec {
                point_size: 23.0,
                ..Default::default()
            },
            max_width: None,
            ..Default::default()
        };
        assert_eq!(
            services.measure_layout(&request).unwrap(),
            renderer.borrow().measure_layout(&request).unwrap()
        );
        assert!(services.capabilities().unwrap().clipping);
        let borrowed = renderer.borrow_mut();
        assert!(services.measure_layout(&request).is_err());
        drop(borrowed);
        drop(renderer);
        assert!(services.capabilities().is_err());
    }

    #[test]
    fn acrylic_requires_capability_valid_parameters_and_opaque_fallback() {
        let supported = RendererCapabilities {
            acrylic_background: true,
            ..Default::default()
        };
        let mut scene = RenderScene {
            background: Color {
                alpha: 255,
                ..Default::default()
            },
            background_material: Some(BackgroundMaterial::Acrylic {
                tint: Color::TRANSPARENT,
                tint_opacity: 0.75,
                luminosity_opacity: 0.9,
            }),
            ..Default::default()
        };
        assert!(scene.validate(RendererCapabilities::default()).is_err());
        assert!(scene.validate(supported).is_ok());
        scene.background.alpha = 128;
        assert!(scene.validate(supported).is_err());
        scene.background.alpha = 255;
        for value in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            for material in [
                BackgroundMaterial::Acrylic {
                    tint: Color::TRANSPARENT,
                    tint_opacity: value,
                    luminosity_opacity: 0.9,
                },
                BackgroundMaterial::Acrylic {
                    tint: Color::TRANSPARENT,
                    tint_opacity: 0.75,
                    luminosity_opacity: value,
                },
            ] {
                scene.background_material = Some(material);
                assert!(scene.validate(supported).is_err());
            }
        }
    }

    #[test]
    fn scene_and_renderer_contract_contains_no_platform_objects() {
        let mut renderer = RecordingRenderer::default();
        let scene = RenderScene {
            size: Size {
                width: 320.0,
                height: 48.0,
            },
            background: Color::TRANSPARENT,
            background_material: None,
            nodes: vec![SceneNode::Text {
                rect: Rect {
                    x: 8.0,
                    y: 8.0,
                    width: 200.0,
                    height: 24.0,
                },
                text: "candidate".into(),
                font: FontSpec::default(),
                color: Color {
                    red: 255,
                    green: 255,
                    blue: 255,
                    alpha: 255,
                },
                flow: TextFlowSpec::default(),
                line_spacing: None,
                caret: None,
            }],
            hit_regions: vec![HitRegion {
                id: "candidate:0".into(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 40.0,
                },
            }],
        };
        renderer
            .present(SurfaceId::Main, &scene, RenderPresentation::default())
            .unwrap();
        assert_eq!(renderer.scenes, [scene]);
    }

    #[test]
    fn scene_validation_rejects_unsupported_or_malformed_nodes() {
        let mut scene = RenderScene {
            size: Size {
                width: 10.0,
                height: 10.0,
            },
            nodes: vec![SceneNode::Image {
                rect: Rect {
                    width: 1.0,
                    height: 1.0,
                    ..Default::default()
                },
                resource: "icon".into(),
                opacity: 1.0,
            }],
            ..Default::default()
        };
        assert!(scene.validate(RendererCapabilities::default()).is_err());
        scene.nodes = vec![SceneNode::FillRect {
            rect: Rect {
                width: f32::NAN,
                height: 1.0,
                ..Default::default()
            },
            color: Color::TRANSPARENT,
            corner_radius: 0.0,
        }];
        assert!(
            scene
                .validate(RendererCapabilities {
                    images: true,
                    ..Default::default()
                })
                .is_err()
        );

        scene.nodes = vec![SceneNode::Text {
            rect: Rect {
                width: 1.0,
                height: 1.0,
                ..Default::default()
            },
            text: "text".into(),
            font: FontSpec {
                family: " ".into(),
                ..Default::default()
            },
            color: Color::TRANSPARENT,
            flow: TextFlowSpec::default(),
            line_spacing: None,
            caret: None,
        }];
        assert!(scene.validate(RendererCapabilities::default()).is_err());
    }
}
