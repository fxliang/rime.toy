//! Platform-neutral rendering contract.
//!
//! Backends produce logical scenes and handle semantic pointer behavior.
//! Renderers own windows, text shaping, platform resources and pixels.
use crate::protocol::model::{PanelPosition, Rect};
use serde::{Deserialize, Serialize};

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
pub struct FontFaceSpec {
    pub family: String,
    pub first: u32,
    pub last: u32,
    pub weight: Option<u16>,
    pub italic: bool,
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
pub struct TextFlowSpec {
    pub vertical: bool,
    pub left_to_right: bool,
    pub wrap: TextWrapMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SceneNode {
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
        /// Renderer-resolved resource key; the Win10 renderer currently treats
        /// this as a filesystem path and caches the decoded bitmap.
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
pub struct RenderScene {
    pub size: Size,
    pub background: Color,
    #[serde(default)]
    pub background_material: Option<BackgroundMaterial>,
    pub nodes: Vec<SceneNode>,
    pub hit_regions: Vec<HitRegion>,
}

impl RenderScene {
    /// Reject malformed geometry before a platform renderer receives it.
    pub fn validate(&self, capabilities: RendererCapabilities) -> Result<(), &'static str> {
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
                    ..
                } => {
                    if !valid_rect(rect)
                        || font.family.trim().is_empty()
                        || !font.point_size.is_finite()
                        || font.point_size <= 0.0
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
        for node_value in &self.nodes {
            node(node_value, capabilities)?;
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
    pub acrylic_background: bool,
    pub vertical_text: bool,
    pub text_wrapping: bool,
    pub color_fonts: bool,
    pub font_fallback: bool,
    pub shadows: bool,
    pub images: bool,
    pub clipping: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextMeasure {
    pub text: String,
    pub font: FontSpec,
    pub max_width: Option<f32>,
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
    Preedit,
    Candidates,
    ModeIndicator,
}

impl SurfaceId {
    pub const ALL: [Self; 4] = [
        Self::Main,
        Self::Preedit,
        Self::Candidates,
        Self::ModeIndicator,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RenderSurface {
    pub id: SurfaceId,
    pub scene: RenderScene,
    pub presentation: RenderPresentation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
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
}

/// Renderer supplied by the UI shell. No backend receives a window handle or
/// platform graphics object through this interface.
pub trait UiRenderer {
    type Error;

    fn capabilities(&self) -> RendererCapabilities;
    fn measure_text(&self, request: &TextMeasure) -> Result<TextMetrics, Self::Error>;
    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: RenderPresentation,
    ) -> Result<(), Self::Error>;
    /// Redraw the existing surface without recalculating window placement,
    /// size, DPI, or visibility.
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

#[derive(Default)]
pub struct RecordingRenderer {
    pub scenes: Vec<RenderScene>,
    pub surfaces: Vec<(SurfaceId, RenderPresentation)>,
}

impl UiRenderer for RecordingRenderer {
    type Error = std::convert::Infallible;

    fn capabilities(&self) -> RendererCapabilities {
        RendererCapabilities {
            acrylic_background: true,
            vertical_text: true,
            text_wrapping: true,
            color_fonts: true,
            font_fallback: true,
            shadows: true,
            images: true,
            clipping: true,
        }
    }

    fn measure_text(&self, request: &TextMeasure) -> Result<TextMetrics, Self::Error> {
        Ok(TextMetrics {
            width: request.text.chars().count() as f32 * request.font.point_size * 0.6,
            height: request.font.point_size,
            baseline: request.font.point_size * 0.8,
        })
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
