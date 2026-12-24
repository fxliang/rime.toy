//! Audit reproductions. UI probes use no engine/hooks/user data; the DComp
//! probe creates an invisible native window and releases it before returning.
//! Kept outside tests/ because these assert intended behavior and currently fail.
use rime_toy::protocol::model::{Candidate, Rect, UiModel};
use rime_toy::protocol::view::{HostUiPort, UiAction};
use rime_toy::transport::local::local_ui_link;
use rime_toy::ui::backends::legacy::{
    CompositionSurfaceConfig, DirectCompositionHost, Frame, LegacyBackend,
    TextFlow, TextMetrics, settings::FontFace,
};
use rime_toy::ui::{PointerEvent, UiBackend, UiSession};

#[derive(Default)]
struct Surface(Option<Frame>);
impl DirectCompositionHost for Surface {
    type Error = std::convert::Infallible;
    type Layout = ();
    fn measure_text(&self, text: &str, _: &[FontFace], _: f32, _: TextFlow) -> Result<TextMetrics, Self::Error> {
        Ok(TextMetrics { extent: (text.chars().count() as f32 * 12., 20.),
            baseline: 16., line_count: 1, ..Default::default() })
    }
    fn set_input_position(&mut self, _: Rect) {}
    fn window_origin(&self) -> (f32, f32) { (0., 0.) }
    fn work_area(&self) -> Rect { Rect { width: 1000., height: 800., ..Default::default() } }
    fn present_frame(&mut self, frame: &Frame, _: CompositionSurfaceConfig) -> Result<(), Self::Error> {
        self.0 = Some(frame.clone()); Ok(())
    }
    fn set_visible(&mut self, _: bool) -> Result<(), Self::Error> { Ok(()) }
}
fn model() -> UiModel {
    let mut m = UiModel { revision: 1, ..Default::default() };
    m.context.preedit.value = "a".into();
    m.context.candidates = vec![Candidate { label: "1".into(), text: "甲".into(), ..Default::default() }];
    m
}
fn point(backend: &LegacyBackend<Surface>) -> (i32, i32) {
    let rect = backend.host().0.as_ref().unwrap().candidate_hits[0].1;
    ((rect.x + rect.width / 2.) as i32, (rect.y + rect.height / 2.) as i32)
}
#[test]
fn release_before_local_repaint_should_still_select() {
    let (mut host, view) = local_ui_link();
    let mut session = UiSession::new(view, LegacyBackend::new(Surface::default()));
    host.publish_model(model()).unwrap();
    session.flush_ui().unwrap();
    let (x,y) = point(session.ui().backend());
    session.handle_pointer(PointerEvent::LeftPress { x, y }).unwrap();
    assert_eq!(host.try_intent().unwrap().unwrap().action, UiAction::HighlightCandidate(0));
    session.handle_pointer(PointerEvent::LeftRelease { x, y }).unwrap();
    assert_eq!(host.try_intent().unwrap().map(|i| i.action), Some(UiAction::SelectCandidate(0)));
}
#[test]
fn cancel_before_local_repaint_should_clear_press() {
    let (mut host, view) = local_ui_link();
    let mut session = UiSession::new(view, LegacyBackend::new(Surface::default()));
    host.publish_model(model()).unwrap();
    session.flush_ui().unwrap();
    let (x,y) = point(session.ui().backend());
    session.handle_pointer(PointerEvent::LeftPress { x, y }).unwrap();
    host.try_intent().unwrap();
    session.handle_pointer(PointerEvent::Cancel).unwrap();
    session.flush_ui().unwrap();
    session.handle_pointer(PointerEvent::LeftRelease { x, y }).unwrap();
    assert!(host.try_intent().unwrap().is_none(), "cancelled press committed");
}
#[test]
fn editing_composition_should_invalidate_old_press_even_if_candidates_match() {
    let mut backend = LegacyBackend::new(Surface::default());
    let mut m = model();
    backend.update(&m).unwrap();
    let (x,y) = point(&backend);
    backend.handle_pointer(PointerEvent::LeftPress { x,y });
    m.context.preedit.value = "ab".into();
    m.revision += 1;
    backend.update(&m).unwrap();
    assert_eq!(backend.handle_pointer(PointerEvent::LeftRelease { x,y }), None);
}
#[test]
fn wheel_on_preedit_should_navigate_as_original_panel_did() {
    let mut backend = LegacyBackend::new(Surface::default());
    backend.update(&model()).unwrap();
    let (x,y) = (13,13); // Inside the preedit line, above the candidate row.
    assert_eq!(backend.handle_pointer(PointerEvent::Wheel { x,y,delta:-120 }),
        Some(UiAction::MoveCandidate { down:true }));
}

#[test]
fn recreation_can_create_second_dcomp_target_before_dropping_the_first() {
    use windows::Win32::Graphics::DirectComposition::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!("audit invisible"),
            WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
        let first: IDCompositionDevice = DCompositionCreateDevice(None).unwrap();
        let target = first.CreateTargetForHwnd(hwnd, true).unwrap();
        let second: IDCompositionDevice = DCompositionCreateDevice(None).unwrap();
        let replacement = second.CreateTargetForHwnd(hwnd, true);
        let result = replacement.as_ref().map(|_| ()).map_err(|e| format!("{e}"));
        drop(replacement);
        drop(target);
        let after_release = second.CreateTargetForHwnd(hwnd, true);
        assert!(after_release.is_ok(), "releasing the old target should permit recovery");
        drop(after_release);
        drop(second);
        drop(first);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
        assert!(result.is_ok(), "{result:?}");
    }
}
