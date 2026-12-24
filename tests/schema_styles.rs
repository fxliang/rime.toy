#![cfg(feature = "librime")]

use rime_toy::host::controller::AppHost;
use rime_toy::protocol::{model::Rect, rime::RimeRequest};
use rime_toy::rime::{LocalRimePort, RimeEngine};
use rime_toy::transport::local::local_ui_link;
use rime_toy::ui::UiSession;
use rime_toy::ui::backends::legacy::{
    CompositionLayout, CompositionSurfaceConfig, DirectCompositionHost, Frame, LegacyBackend,
    TextFlow, TextMetrics, settings::FontFace,
};
use rime_toy::ui::config::UiConfig;
use std::{convert::Infallible, fs, path::PathBuf};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// This fixture exercises idle schema changes only. Real Rime and the actual
/// backend/session select the styles, but no desktop window or hook is created.
struct InvisibleHost;
impl DirectCompositionHost for InvisibleHost {
    type Error = Infallible;
    type Layout = ();
    fn measure_text(
        &self,
        _: &str,
        _: &[FontFace],
        _: f32,
        _: TextFlow,
    ) -> Result<TextMetrics, Infallible> {
        panic!("idle schema changes must not measure candidate text")
    }
    fn work_area(&self) -> Rect {
        Rect::default()
    }
    fn window_origin(&self) -> (f32, f32) {
        (0., 0.)
    }
    fn present_frame(&mut self, _: &Frame, _: CompositionSurfaceConfig) -> Result<(), Infallible> {
        panic!("idle schema changes must not present a candidate frame")
    }
    fn set_input_position(&mut self, _: Rect) {}
    fn set_visible(&mut self, visible: bool) -> Result<(), Infallible> {
        assert!(!visible);
        Ok(())
    }
}

#[test]
fn real_schema_switches_select_ui_overrides_and_reload_without_engine_changes() {
    let root = std::env::temp_dir().join(format!(
        "rime-schema-style-dll-{}-{}",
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
    let log = root.join("log");
    for dir in [&shared, &user, &log] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(
        shared.join("default.yaml"),
        "config_version: '1'\nschema_list:\n  - schema: style_alpha\n  - schema: style_beta\n",
    )
    .unwrap();
    for id in ["style_alpha", "style_beta"] {
        fs::write(shared.join(format!("{id}.schema.yaml")), format!(
            "schema:\n  schema_id: {id}\n  name: {id}\n  version: '1'\nengine:\n  processors: [ ascii_composer ]\nascii_composer:\n  switch_key:\n    Shift_L: commit_code\n"
        )).unwrap();
    }
    let path = root.join("rime.toy.ui.toml");
    let text = r#"
        [backends.legacy.style]
        font_point = 12
        [backends.legacy.style.layout]
        type = "vertical"
        [backends.legacy.schema_styles.style_alpha]
        font_point = 24
        [backends.legacy.schema_styles.style_alpha.layout]
        type = "horizontal"
    "#;
    fs::write(&path, text).unwrap();
    let engine = RimeEngine::initialize(&shared, &user, &log).unwrap();
    let (link, view) = local_ui_link();
    let mut host = AppHost::with_notifications(LocalRimePort::new(engine), link, "en", 0);
    let mut backend = LegacyBackend::new(InvisibleHost);
    backend
        .set_config(UiConfig::load_legacy_config(&path).unwrap())
        .unwrap();
    let mut session = UiSession::new(view, backend);
    host.request(RimeRequest::GetState).unwrap();
    assert_eq!(host.model().status.schema_id, "style_alpha");
    for id in ["style_alpha", "style_beta", "style_alpha"] {
        if host.model().status.schema_id != id {
            host.request(RimeRequest::SelectSchema {
                schema_id: id.into(),
            })
            .unwrap();
        }
        assert!(host.model().context.is_empty());
        host.publish_model().unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().model(), host.model());
        let style = session.ui().backend().style();
        let (size, layout) = if id == "style_alpha" {
            (32., CompositionLayout::Horizontal)
        } else {
            (16., CompositionLayout::Vertical)
        };
        assert_eq!(style.font_size, size);
        assert_eq!(style.layout, layout);
    }
    let model = host.model().clone();
    fs::write(&path, text.replace("font_point = 24", "font_point = 30")).unwrap();
    host.reload_ui_config().unwrap();
    assert!(session.take_config_reload().unwrap());
    session.ui_mut().backend_mut().reload_config(&path).unwrap();
    session.ui_mut().mark_dirty();
    session.flush_ui().unwrap();
    assert_eq!(session.ui().backend().style().font_size, 40.);
    assert_eq!(session.ui().model(), &model);
    assert_eq!(host.model(), &model);

    fs::write(
        &path,
        format!("{text}\n[backends.legacy.schema_styles.unused]\nfont_point=0"),
    )
    .unwrap();
    assert!(session.ui_mut().backend_mut().reload_config(&path).is_err());
    assert_eq!(session.ui().backend().style().font_size, 40.);
    assert_eq!(host.model(), &model);

    // Both configuration owners consume the same application identity, while
    // the engine never receives fonts/layout and UI never receives app_options.
    host.configure_app_options(std::collections::BTreeMap::from([
        (
            "Terminal.EXE".into(),
            std::collections::BTreeMap::from([("ascii_mode".into(), true)]),
        ),
        (
            "editor.exe".into(),
            std::collections::BTreeMap::from([("ascii_mode".into(), false)]),
        ),
    ]))
    .unwrap();
    fs::write(&path, format!("{text}\n[backends.legacy.app_styles.'terminal.exe']\nfont_point=21\n[backends.legacy.app_styles.'editor.exe']\nfont_point=15")).unwrap();
    session.ui_mut().backend_mut().reload_config(&path).unwrap();
    for (app, ascii, size) in [
        (Some("Terminal.EXE"), true, 28.0),
        (Some("editor.exe"), false, 20.0),
        (Some("terminal.exe"), true, 28.0),
        (Some("unmatched.exe"), false, 32.0),
        (None, false, 32.0),
    ] {
        host.input_target_changed().unwrap();
        host.set_application(
            app.map(|name| rime_toy::protocol::application::ApplicationInfo {
                executable: name.into(),
            }),
        );
        host.sync_application_options().unwrap();
        host.publish_model().unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().model(), host.model());
        assert_eq!(host.model().status.ascii_mode, ascii);
        assert_eq!(session.ui().backend().style().font_size, size);
    }
    host.set_application(Some(rime_toy::protocol::application::ApplicationInfo {
        executable: "terminal.exe".into(),
    }));
    host.sync_application_options().unwrap();
    host.request(RimeRequest::SetOption {
        name: "ascii_mode".into(),
        enabled: false,
    })
    .unwrap();
    host.sync_application_options().unwrap();
    assert!(
        !host.model().status.ascii_mode,
        "same app must retain manual changes"
    );
    host.request(RimeRequest::SelectSchema {
        schema_id: "style_beta".into(),
    })
    .unwrap();
    assert!(
        host.model().status.ascii_mode,
        "schema change must reapply app options"
    );
    host.set_application(None);
    host.sync_application_options().unwrap();
    assert!(
        !host.model().status.ascii_mode,
        "leaving restores entry snapshot"
    );
    host.set_application(Some(rime_toy::protocol::application::ApplicationInfo {
        executable: "terminal.exe".into(),
    }));
    host.sync_application_options().unwrap();
    host.begin_redeploy().unwrap();
    host.set_application(Some(rime_toy::protocol::application::ApplicationInfo {
        executable: "editor.exe".into(),
    }));
    host.sync_application_options().unwrap(); // Must not touch an engine in maintenance.
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while host.poll_redeploy().unwrap() == rime_toy::protocol::rime::RedeployState::Running {
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    host.finish_redeploy().unwrap();
    assert!(!host.model().status.ascii_mode);
    host.set_application(Some(rime_toy::protocol::application::ApplicationInfo {
        executable: "terminal.exe".into(),
    }));
    host.sync_application_options().unwrap();
    assert!(host.model().status.ascii_mode);
    // Replacing/removing rules while staying in the same app must restore the
    // original baseline rather than snapshot the already forced ASCII mode.
    let live_path = root.join("host.toml");
    fs::write(&live_path, "[app_options.'terminal.exe']\nascii_mode=false").unwrap();
    let live = rime_toy::host::config::AppConfig::load_existing(&live_path).unwrap();
    host.configure_app_options(live.app_options).unwrap();
    host.sync_application_options().unwrap();
    assert!(!host.model().status.ascii_mode);
    fs::write(&live_path, "[app_options.'terminal.exe']\nascii_mode=true").unwrap();
    let live = rime_toy::host::config::AppConfig::load_existing(&live_path).unwrap();
    host.configure_app_options(live.app_options).unwrap();
    host.sync_application_options().unwrap();
    assert!(host.model().status.ascii_mode);
    fs::write(
        &live_path,
        "[app_options.'terminal.exe']\ninline_preedit=true",
    )
    .unwrap();
    assert!(rime_toy::host::config::AppConfig::load_existing(&live_path).is_err());
    assert!(host.model().status.ascii_mode);
    host.configure_app_options(Default::default()).unwrap();
    host.sync_application_options().unwrap();
    assert!(!host.model().status.ascii_mode);
}
