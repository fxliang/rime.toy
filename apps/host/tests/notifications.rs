#![cfg(feature = "librime")]

use rime_toy::host::controller::AppHost;
use rime_toy::protocol::key::{KeyAction, KeyEvent, Modifiers};
use rime_toy::protocol::model::AuxiliaryKind;
use rime_toy::protocol::rime::{RedeployState, RimeRequest};
use rime_toy::protocol::view::ViewHostPort;
use rime_toy::rime::{LocalRimePort, RimeEngine};
use rime_toy::transport::local::local_ui_link;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Exercise the actual DLL in its own test process with a tiny dictionary-free
/// schema. No keyboard hook, desktop window or user configuration is involved.
#[test]
fn shift_and_other_switches_publish_auxiliary_before_and_after_redeploy() {
    let root = std::env::temp_dir().join(format!(
        "rime-toy-notices-{}-{}",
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
        "config_version: '1'\nschema_list:\n  - schema: test_switches\n  - schema: alternate\nswitcher:\n  save_options: [ full_shape, radio_one, radio_two ]\n",
    )
    .unwrap();
    fs::write(shared.join("alternate.schema.yaml"), "schema:\n  schema_id: alternate\n  name: Alternate\n  version: '1'\n  zhung_icon: backup.ico\nengine:\n  processors: [ ascii_composer ]\nascii_composer:\n  switch_key:\n    Shift_L: commit_code\n").unwrap();
    fs::create_dir(user.join("icons")).unwrap();
    fs::create_dir(shared.join("icons")).unwrap();
    fs::write(
        shared.join("backup.ico"),
        include_bytes!("../../../resource/zh.ico"),
    )
    .unwrap();
    fs::write(
        shared.join("icons/中.ico"),
        include_bytes!("../../../resource/zh.ico"),
    )
    .unwrap();
    fs::write(
        user.join("icons/中.ico"),
        include_bytes!("../../../resource/rime.toy.ico"),
    )
    .unwrap();
    fs::write(
        shared.join("ascii.ico"),
        include_bytes!("../../../resource/en.ico"),
    )
    .unwrap();
    fs::write(
        user.join("full.ico"),
        include_bytes!("../../../resource/full.ico"),
    )
    .unwrap();
    fs::write(
        shared.join("test_switches.schema.yaml"),
        r#"
schema:
  schema_id: test_switches
  name: Test
  version: '1'
  icon: icons/中.ico
  zhung_icon: backup.ico
  ascii_icon: ascii.ico
  full_icon: full.ico
  half_icon: missing.ico
switches:
  - name: ascii_mode
    reset: 0
    states: [ 中文, ABC ]
  - name: full_shape
    reset: 0
    states: [ 半寬文字, 全寬文字 ]
  - name: ascii_punct
    reset: 0
    states: [ 中文標點, 西文標點 ]
  - options: [ radio_one, radio_two ]
    states: [ 第一, 第二 ]
    abbrev: [ 壹, 貳 ]
engine:
  processors: [ ascii_composer ]
ascii_composer:
  switch_key:
    Shift_L: commit_code
"#,
    )
    .unwrap();

    let engine =
        RimeEngine::initialize_with_options(&shared, &user, &logs, &[("soft_cursor", true)])
            .unwrap();
    let (link, mut view) = local_ui_link();
    let mut host = AppHost::with_notifications(LocalRimePort::new(engine), link, "en", 1200);
    host.request(RimeRequest::GetState).unwrap();
    assert_eq!(host.model().status.schema_id, "test_switches");
    assert!(host.model().context.is_empty());
    host.refresh_schema_icons().unwrap();
    let icons = host.model().schema_icons.clone();
    assert_eq!(icons.chinese, Some(user.join("icons/中.ico")));
    assert_eq!(icons.ascii, Some(shared.join("ascii.ico")));
    assert_eq!(icons.full, Some(user.join("full.ico")));
    assert_eq!(icons.half, None);
    fs::remove_file(user.join("icons/中.ico")).unwrap();
    host.refresh_schema_icons().unwrap();
    assert_eq!(host.model().schema_icons, icons);
    for (ascii, label) in [(true, "ABC"), (false, "中文")] {
        for action in [KeyAction::Press, KeyAction::Release] {
            host.process_key(KeyEvent {
                action,
                keysym: 0xffe1,
                scan_code: 0x2a,
                modifiers: Modifiers::from_bits(if action == KeyAction::Press {
                    Modifiers::SHIFT
                } else {
                    0
                }),
                repeat: false,
            })
            .unwrap();
        }
        host.publish_model().unwrap();
        let model = view.try_model().unwrap().unwrap();
        assert_eq!(model.schema_icons, icons);
        assert_eq!(model.status.ascii_mode, ascii);
        assert_eq!(model.context.auxiliary.value, label);
        assert_eq!(model.context.auxiliary_kind, Some(AuxiliaryKind::AsciiMode));
        assert!(model.context.candidates.is_empty());
    }
    for (enabled, label) in [(true, "全寬文字"), (false, "半寬文字")] {
        host.request(RimeRequest::SetOption {
            name: "full_shape".into(),
            enabled,
        })
        .unwrap();
        assert_eq!(host.model().context.auxiliary.value, label);
        assert_eq!(
            host.model().context.auxiliary_kind,
            Some(AuxiliaryKind::FullShape)
        );
    }
    host.begin_redeploy().unwrap();
    assert_eq!(host.model().context.auxiliary.value, "Deploying");
    let limit = Instant::now() + Duration::from_secs(30);
    while host.poll_redeploy().unwrap() == RedeployState::Running {
        assert!(Instant::now() < limit, "maintenance did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    host.finish_redeploy().unwrap();
    host.refresh_schema_icons().unwrap();
    assert_ne!(host.model().schema_icons.generation, icons.generation);
    assert_eq!(
        host.model().schema_icons.chinese,
        Some(shared.join("icons/中.ico"))
    );
    assert_eq!(host.model().context.auxiliary.value, "Deployment completed");
    host.request(RimeRequest::ToggleOption {
        name: "ascii_punct".into(),
    })
    .unwrap();
    assert_eq!(host.model().context.auxiliary.value, "西文標點");
    assert_eq!(
        host.model().context.auxiliary_kind,
        Some(AuxiliaryKind::Option)
    );
    assert!(host.expire_notification(host.notification_deadline().unwrap()));
    host.publish_model().unwrap();
    assert!(view.try_model().unwrap().unwrap().context.is_empty());
    host.request(RimeRequest::SelectSchema {
        schema_id: "alternate".into(),
    })
    .unwrap();
    host.refresh_schema_icons().unwrap();
    assert_eq!(host.model().status.schema_id, "alternate");
    assert_eq!(
        host.model().schema_icons.chinese,
        Some(shared.join("backup.ico"))
    );
    assert!(host.model().schema_icons.ascii.is_none());
    host.request(RimeRequest::SelectSchema {
        schema_id: "test_switches".into(),
    })
    .unwrap();
    let rime_toy::protocol::rime::RimeResponse::Options(options) =
        host.request(RimeRequest::GetOptionList).unwrap()
    else {
        panic!("missing switches")
    };
    assert!(
        options
            .iter()
            .any(|item| item.name == "full_shape" && item.label == "半寬文字 -> 全寬文字")
    );
    assert!(
        options
            .iter()
            .any(|item| item.name == "radio_two" && item.group.is_some() && item.label == "貳")
    );
    host.request(RimeRequest::SelectMenuOption {
        schema_id: "test_switches".into(),
        name: "radio_two".into(),
    })
    .unwrap();
    use rime_toy::protocol::rime::RimeResponse;
    assert_eq!(
        host.request(RimeRequest::GetOption {
            name: "radio_two".into()
        })
        .unwrap(),
        RimeResponse::Bool(true)
    );
    assert_eq!(
        host.request(RimeRequest::GetOption {
            name: "radio_one".into()
        })
        .unwrap(),
        RimeResponse::Bool(false)
    );
    host.request(RimeRequest::SelectMenuOption {
        schema_id: "test_switches".into(),
        name: "ascii_punct".into(),
    })
    .unwrap();
    assert!(
        host.request(RimeRequest::SelectMenuOption {
            schema_id: "alternate".into(),
            name: "radio_two".into()
        })
        .is_err()
    );
    host.begin_sync().unwrap();
    assert_eq!(
        host.model().context.auxiliary.value,
        "Synchronizing user data"
    );
    let limit = Instant::now() + Duration::from_secs(30);
    while host.poll_redeploy().unwrap() == RedeployState::Running {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(10));
    }
    host.finish_redeploy().unwrap();
    assert!(!host.deployment_failed());
    assert_eq!(
        host.model().context.auxiliary.value,
        "User data synchronized"
    );
    assert!(
        user.join("sync").is_dir(),
        "sync must create an actual user-data backup directory"
    );
    let persisted = fs::read_to_string(user.join("user.yaml")).unwrap();
    assert!(persisted.contains("radio_two: true"), "{persisted}");
    assert!(!persisted.contains("ascii_punct:"), "{persisted}");
    assert_eq!(
        host.request(RimeRequest::GetOption {
            name: "radio_two".into()
        })
        .unwrap(),
        RimeResponse::Bool(true)
    );
}
