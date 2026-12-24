#![cfg(feature = "librime")]

use rime_toy::host::controller::AppHost;
use rime_toy::protocol::key::{KeyAction, KeyEvent, Modifiers};
use rime_toy::protocol::model::Rect;
use rime_toy::protocol::rime::RimeRequest;
use rime_toy::protocol::view::{UiAction, UiIntent, ViewHostPort};
use rime_toy::rime::{LocalRimePort, RimeEngine};
use rime_toy::transport::local::local_ui_link;
use rime_toy::ui::backends::legacy::{
    CompositionSurfaceConfig, DirectCompositionHost, Frame, LegacyBackend, TextFlow, TextMetrics,
    settings::{BackendSettings, FontFace},
};
use rime_toy::ui::{UiBackend, UiSession};
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn real_dll_moves_highlight_pages_and_rejects_stale_wheel_intents() {
    let root = std::env::temp_dir().join(format!(
        "rime-toy-navigation-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let _fixture = Fixture(root.clone());
    let shared = root.join("shared");
    let user = root.join("usr");
    let logs = root.join("log");
    for dir in [&shared, &user, &logs] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(
        shared.join("default.yaml"),
        "config_version: '1'\nschema_list:\n  - schema: navigation\n",
    )
    .unwrap();
    fs::write(
        shared.join("navigation.schema.yaml"),
        r#"
schema:
  schema_id: navigation
  name: Navigation
  version: '1'
menu:
  page_size: 3
engine:
  processors: [ speller, selector, express_editor ]
  segmentors: [ abc_segmentor ]
  translators: [ table_translator ]
speller:
  alphabet: abce
translator:
  dictionary: navigation
  enable_user_dict: false
"#,
    )
    .unwrap();
    fs::write(shared.join("navigation.dict.yaml"), "---\nname: navigation\nversion: '1'\nsort: original\n...\n一\ta\n二\ta\n三\ta\n四\ta\n五\ta\n六\ta\n七\ta\n鹅\te\n").unwrap();
    let engine = RimeEngine::initialize(&shared, &user, &logs).unwrap();
    let (link, mut view) = local_ui_link();
    let mut host = AppHost::new(LocalRimePort::new(engine), link);
    // Exercise the real adapter mask conversion: Mod4 (bit 6) is not
    // Super (bit 26), and must not turn Win+E into ordinary speller input.
    for action in [KeyAction::Press, KeyAction::Release] {
        let update = host
            .process_key(KeyEvent {
                keysym: 'e' as u32,
                scan_code: 0x12,
                modifiers: Modifiers::from_bits(Modifiers::SUPER),
                action,
                repeat: false,
            })
            .unwrap();
        assert!(!update.consumed);
        assert!(update.commit.is_none());
        assert!(host.model().context.is_empty());
        assert!(!host.model().status.composing);
    }
    let update = host
        .process_key(KeyEvent {
            keysym: 'e' as u32,
            scan_code: 0x12,
            modifiers: Modifiers::default(),
            action: KeyAction::Press,
            repeat: false,
        })
        .unwrap();
    assert!(update.consumed);
    assert_eq!(host.model().context.candidates[0].text, "鹅");
    host.request(RimeRequest::ClearComposition).unwrap();
    host.process_key(KeyEvent {
        keysym: 'a' as u32,
        scan_code: 0,
        modifiers: Modifiers::default(),
        action: KeyAction::Press,
        repeat: false,
    })
    .unwrap();
    assert_eq!(host.model().context.candidates.len(), 3);
    assert_eq!(host.model().context.highlighted, 0);
    assert_eq!(host.model().context.commit_preview.as_deref(), Some("一"));
    let initial_revision = host.model().revision;
    for (action, page, highlighted) in [
        (UiAction::MoveCandidate { down: true }, 0, 1),
        (UiAction::MoveCandidate { down: false }, 0, 0),
        (UiAction::MoveCandidate { down: true }, 0, 1),
        (UiAction::MoveCandidate { down: true }, 0, 2),
        (UiAction::MoveCandidate { down: true }, 1, 0),
        (UiAction::MoveCandidate { down: false }, 0, 2),
        (UiAction::ScrollCandidates { down: true }, 1, 2),
        (UiAction::ScrollCandidates { down: false }, 0, 2),
    ] {
        view.send_intent(UiIntent {
            revision: host.model().revision,
            action,
        })
        .unwrap();
        let update = host.process_ui_action().unwrap().unwrap();
        assert!(update.commit.is_none());
        assert_eq!(
            (host.model().context.page, host.model().context.highlighted),
            (page, highlighted),
            "{action:?}"
        );
    }
    let current = host.model().clone();
    view.send_intent(UiIntent {
        revision: host.model().revision,
        action: UiAction::HighlightCandidate(0),
    })
    .unwrap();
    let hovered = host.process_ui_action().unwrap().unwrap();
    assert!(hovered.commit.is_none());
    assert_eq!(host.model().context.highlighted, 0);
    assert_eq!(host.model().context.page, current.context.page);
    view.send_intent(UiIntent {
        revision: host.model().revision,
        action: UiAction::HighlightCandidate(usize::MAX),
    })
    .unwrap();
    let invalid = host.process_ui_action().unwrap().unwrap();
    assert!(!invalid.consumed && invalid.commit.is_none());
    assert_eq!(host.model().context.highlighted, 0);
    let current = host.model().clone();
    view.send_intent(UiIntent {
        revision: initial_revision,
        action: UiAction::HighlightCandidate(1),
    })
    .unwrap();
    assert!(host.process_ui_action().unwrap().is_none());
    assert_eq!(host.model(), &current);
    // A window/focus transition cancels the real engine session and invalidates
    // an already queued selection without committing into the next target.
    let old_revision = host.model().revision;
    view.send_intent(UiIntent {
        revision: old_revision,
        action: UiAction::SelectCandidate(0),
    })
    .unwrap();
    host.input_target_changed().unwrap();
    assert!(host.process_ui_action().unwrap().is_none());
    assert!(host.model().revision > old_revision);
    host.publish_model().unwrap();
    assert!(view.try_model().unwrap().unwrap().context.is_empty());
    host.request(RimeRequest::GetState).unwrap();
    assert!(host.model().context.is_empty());
    assert!(!host.model().status.composing);
    let update = host
        .process_key(KeyEvent {
            keysym: 'a' as u32,
            scan_code: 0,
            modifiers: Modifiers::default(),
            action: KeyAction::Press,
            repeat: false,
        })
        .unwrap();
    assert!(update.commit.is_none());
    assert_eq!(host.model().context.candidates.len(), 3);
    host.input_target_changed().unwrap();
    assert!(host.model().context.candidates.is_empty());

    // Negative margins hide only the view: the real engine must still accept
    // composition and keyboard selection with the full semantic model intact.
    let settings: BackendSettings = toml::from_str("[style.layout]\nmargin_x=-1").unwrap();
    let mut backend = LegacyBackend::new(HiddenHost);
    backend.set_style(settings.resolve().unwrap()).unwrap();
    let mut session = UiSession::new(view, backend);
    let key = |keysym| KeyEvent {
        keysym,
        scan_code: 0,
        modifiers: Modifiers::default(),
        action: KeyAction::Press,
        repeat: false,
    };
    assert!(host.process_key(key('a' as u32)).unwrap().consumed);
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    assert_eq!(session.ui().model(), host.model());
    assert_eq!(session.ui().model().context.candidates.len(), 3);
    let selected = host.process_key(key(' ' as u32)).unwrap();
    assert_eq!(selected.commit.as_deref(), Some("一"));
    assert!(host.model().context.is_empty());
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    assert_eq!(session.ui().model(), host.model());

    // A real legacy presentation reports its navigation to the real engine.
    // No global hooks, native windows or user data are involved.
    let (link, view) = local_ui_link();
    host.replace_ui_port(link);
    let settings: BackendSettings =
        toml::from_str("[style]\nvertical_auto_reverse=true\n[style.layout]\ntype='vertical'")
            .unwrap();
    let mut backend = LegacyBackend::new(NavigationHost::default());
    backend.set_style(settings.resolve().unwrap()).unwrap();
    let mut session = UiSession::new(view, backend);
    host.process_key(key('a' as u32)).unwrap();
    host.update_input_position(Rect {
        x: 100.0,
        y: 760.0,
        height: 20.0,
        ..Default::default()
    });
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    use rime_toy::protocol::view::{NavigationKey, NavigationMap};
    assert_eq!(
        session
            .ui()
            .backend()
            .navigation_map()
            .map(NavigationKey::Up),
        NavigationKey::Down
    );
    let frame = session.ui().backend().host().0.as_ref().unwrap();
    assert!(frame.candidate_hits[0].1.y > frame.candidate_hits[1].1.y);
    for (keysym, expected) in [
        (0xff52, (0, 1)),
        (0xff52, (0, 2)),
        (0xff52, (1, 0)),
        (0xff54, (0, 2)),
    ] {
        for action in [KeyAction::Press, KeyAction::Release] {
            host.process_key(KeyEvent {
                action,
                ..key(keysym)
            })
            .unwrap();
        }
        assert_eq!(
            (host.model().context.page, host.model().context.highlighted),
            expected
        );
        host.publish_model().unwrap();
        session.flush_ui().unwrap();
    }
    // A new below-anchor presentation restores the ordinary mapping.
    host.update_input_position(Rect {
        x: 100.0,
        y: 100.0,
        height: 20.0,
        ..Default::default()
    });
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    assert_eq!(
        session.ui().backend().navigation_map(),
        NavigationMap::default()
    );
    host.process_key(key(0xff52)).unwrap();
    assert_eq!(host.model().context.highlighted, 1);
    host.process_key(KeyEvent {
        action: KeyAction::Release,
        ..key(0xff52)
    })
    .unwrap();

    // Commit previews cross the engine/model boundary as semantic text. Only
    // the backend formats preview_all; neither it nor a repaint commits text.
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    let snapshot = host.model().clone();
    let preview: BackendSettings = toml::from_str("[style]\npreedit_type='preview_all'").unwrap();
    session
        .ui_mut()
        .backend_mut()
        .set_style(preview.resolve().unwrap())
        .unwrap();
    session.ui_mut().mark_dirty();
    session.flush_ui().unwrap();
    assert_eq!(session.ui().model(), &snapshot);
    assert!(session.ui().backend().host().0.as_ref().unwrap().commands.iter().any(|command|
        matches!(command, rime_toy::ui::backends::legacy::DrawCommand::Text { value, .. }
            if value.contains('['))));

    // A physical press highlights without commit; the matching release selects
    // using the newly presented engine revision after the highlight roundtrip.
    let rect = session
        .ui()
        .backend()
        .host()
        .0
        .as_ref()
        .unwrap()
        .candidate_hits[2]
        .1;
    let (x, y) = (
        (100.0 + rect.x + rect.width / 2.0) as i32,
        (100.0 + rect.y + rect.height / 2.0) as i32,
    );
    assert!(
        session
            .handle_pointer(rime_toy::ui::PointerEvent::LeftPress { x, y })
            .unwrap()
    );
    let press = host.process_ui_action().unwrap().unwrap();
    assert!(press.commit.is_none());
    assert_eq!(host.model().context.highlighted, 2);
    host.publish_model().unwrap();
    session.flush_ui().unwrap();
    let rect = session
        .ui()
        .backend()
        .host()
        .0
        .as_ref()
        .unwrap()
        .candidate_hits[2]
        .1;
    let (x, y) = (
        (100.0 + rect.x + rect.width / 2.0) as i32,
        (100.0 + rect.y + rect.height / 2.0) as i32,
    );
    assert!(
        session
            .handle_pointer(rime_toy::ui::PointerEvent::LeftRelease { x, y })
            .unwrap()
    );
    assert_eq!(
        host.process_ui_action().unwrap().unwrap().commit.as_deref(),
        Some("三")
    );
}

#[derive(Default)]
struct NavigationHost(Option<Frame>);
impl DirectCompositionHost for NavigationHost {
    type Error = std::convert::Infallible;
    type Layout = ();
    fn measure_text(
        &self,
        text: &str,
        _: &[FontFace],
        _: f32,
        _: TextFlow,
    ) -> Result<TextMetrics, Self::Error> {
        Ok(TextMetrics {
            extent: (text.chars().count() as f32 * 12.0, 20.0),
            baseline: 16.0,
            line_count: 1,
            ..Default::default()
        })
    }
    fn work_area(&self) -> Rect {
        Rect {
            width: 1024.0,
            height: 768.0,
            ..Default::default()
        }
    }
    fn window_origin(&self) -> (f32, f32) {
        (100.0, 100.0)
    }
    fn present_frame(
        &mut self,
        frame: &Frame,
        _: CompositionSurfaceConfig,
    ) -> Result<(), Self::Error> {
        self.0 = Some(frame.clone());
        Ok(())
    }
    fn set_input_position(&mut self, _: Rect) {}
    fn set_visible(&mut self, _: bool) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// No HWND, global hook or desktop effects. A hidden composition must skip
/// measuring/presenting entirely, both while typing and after keyboard commit.
struct HiddenHost;
impl DirectCompositionHost for HiddenHost {
    type Error = std::convert::Infallible;
    type Layout = ();
    fn measure_text(
        &self,
        _: &str,
        _: &[FontFace],
        _: f32,
        _: TextFlow,
    ) -> Result<TextMetrics, Self::Error> {
        panic!("hidden composition must not measure text")
    }
    fn work_area(&self) -> Rect {
        Rect::default()
    }
    fn window_origin(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
    fn present_frame(&mut self, _: &Frame, _: CompositionSurfaceConfig) -> Result<(), Self::Error> {
        panic!("hidden composition must not present a frame")
    }
    fn set_input_position(&mut self, _: Rect) {}
    fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error> {
        assert!(!visible);
        Ok(())
    }
}
