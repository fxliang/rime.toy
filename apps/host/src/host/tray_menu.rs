//! Snapshot-driven tray actions; no menu callback owns an engine borrow.
use super::config::PositionMode;
use super::notifications::Language;
use crate::protocol::rime::OptionSwitch;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Enable,
    Schema(String),
    Option { schema: String, name: String },
    Position(PositionMode),
    Language(&'static str),
    Directory(Directory),
    Debug,
    Sync,
    Deploy,
    Backend(String),
    RefreshBackends,
    UiSettings,
    RestartUi,
    RestartHost,
    Quit,
    ToggleAscii,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Directory {
    Logs,
    Shared,
    User,
    Executable,
}

pub(super) struct Snapshot {
    pub enabled: bool,
    pub busy: bool,
    pub debug: bool,
    pub language: String,
    pub position: PositionMode,
    pub backend: String,
    pub backends: Vec<crate::protocol::view::BackendEntry>,
    pub schema: String,
    pub schemas: Vec<(String, String)>,
    pub options: Vec<OptionSwitch>,
}
pub(super) enum Item {
    Separator,
    Action {
        text: String,
        command: Command,
        checked: bool,
        enabled: bool,
    },
    Submenu(String, Vec<Item>),
}
pub(super) fn text(language: &str, values: [&str; 3]) -> String {
    values[match Language::resolve(language) {
        Language::English => 0,
        Language::Simplified => 1,
        Language::Traditional => 2,
    }]
    .into()
}
fn action(text: String, command: Command, checked: bool, enabled: bool) -> Item {
    Item::Action {
        text,
        command,
        checked,
        enabled,
    }
}
fn backend_items(snapshot: &Snapshot) -> Vec<Item> {
    let t = |values| text(&snapshot.language, values);
    let mut backends: Vec<_> = snapshot
        .backends
        .iter()
        .map(|backend| {
            let label = match backend.id.as_str() {
                "legacy" => t(["Legacy", "Legacy（兼容）", "Legacy（相容）"]),
                "abc" => t(["ABC", "智能 ABC", "智慧 ABC"]),
                _ => backend.name.clone(),
            };
            // Plugin IDs are runtime-qualified, including invalid discovery entries.
            let plugin = backend.id.contains(':');
            (plugin, label.to_lowercase(), label, backend)
        })
        .collect();
    backends.sort_by(|a, b| (&a.0, &a.1, &a.3.id).cmp(&(&b.0, &b.1, &b.3.id)));
    let mut items = Vec::new();
    let mut previous_group = None;
    for (plugin, _, label, backend) in backends {
        if previous_group.is_some_and(|previous| previous != plugin) {
            items.push(Item::Separator);
        }
        let label = if let Some(error) = &backend.error {
            format!("{label} ({error})")
        } else {
            label
        };
        items.push(action(
            label,
            Command::Backend(backend.id.clone()),
            snapshot.backend == backend.id,
            backend.available,
        ));
        previous_group = Some(plugin);
    }
    if !items.is_empty() {
        items.push(Item::Separator);
    }
    items.push(action(
        t(["Refresh backends", "刷新后端列表", "重新整理後端清單"]),
        Command::RefreshBackends,
        false,
        true,
    ));
    items
}
pub(super) fn items(snapshot: &Snapshot) -> Vec<Item> {
    use Command::*;
    let t = |values| text(&snapshot.language, values);
    let active = snapshot.enabled && !snapshot.busy;
    let schemas = snapshot
        .schemas
        .iter()
        .map(|(id, name)| {
            action(
                name.clone(),
                Schema(id.clone()),
                *id == snapshot.schema,
                active,
            )
        })
        .collect();
    let mut options = Vec::new();
    let mut previous_group = None;
    for option in &snapshot.options {
        if option.group != previous_group && !options.is_empty() {
            options.push(Item::Separator);
        }
        options.push(action(
            option.label.clone(),
            Option {
                schema: snapshot.schema.clone(),
                name: option.name.clone(),
            },
            option.checked,
            active,
        ));
        previous_group = option.group;
    }
    let positions = [
        (PositionMode::Mouse, ["Mouse", "跟随鼠标", "跟隨滑鼠"]),
        (
            PositionMode::Auto,
            ["Caret (automatic)", "跟随光标（自动）", "跟隨游標（自動）"],
        ),
        (PositionMode::Center, ["Center", "居中", "置中"]),
        (PositionMode::TopLeft, ["Top left", "左上", "左上"]),
        (
            PositionMode::TopCenter,
            ["Top center", "顶部居中", "頂部置中"],
        ),
        (PositionMode::TopRight, ["Top right", "右上", "右上"]),
        (PositionMode::BottomLeft, ["Bottom left", "左下", "左下"]),
        (
            PositionMode::BottomCenter,
            ["Bottom center", "底部居中", "底部置中"],
        ),
        (PositionMode::BottomRight, ["Bottom right", "右下", "右下"]),
    ]
    .into_iter()
    .map(|(mode, label)| action(t(label), Position(mode), mode == snapshot.position, true))
    .collect();
    let language = super::notifications::Language::resolve(&snapshot.language);
    vec![
        action(
            t(["Use rime.toy", "启用 rime.toy", "啟用 rime.toy"]),
            Enable,
            snapshot.enabled,
            !snapshot.busy,
        ),
        Item::Separator,
        Item::Submenu(t(["Input scheme", "输入方案", "輸入方案"]), schemas),
        Item::Submenu(t(["Options", "方案选项", "方案選項"]), options),
        Item::Submenu(t(["Position", "候选窗位置", "候選窗位置"]), positions),
        Item::Submenu(
            t(["UI backend", "UI 后端", "UI 後端"]),
            backend_items(snapshot),
        ),
        Item::Separator,
        action(
            t(["UI settings…", "UI 设置…", "UI 設定…"]),
            UiSettings,
            false,
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.join("rime.toy.settings.exe")))
                .is_some_and(|p| p.is_file()),
        ),
        action(
            t(["Open log directory", "打开日志目录", "開啟日誌目錄"]),
            Directory(self::Directory::Logs),
            false,
            true,
        ),
        action(
            t(["Open shared data", "打开共享数据目录", "開啟共享資料目錄"]),
            Directory(self::Directory::Shared),
            false,
            true,
        ),
        action(
            t(["Open user data", "打开用户数据目录", "開啟使用者資料目錄"]),
            Directory(self::Directory::User),
            false,
            true,
        ),
        action(
            t(["Open program directory", "打开程序目录", "開啟程式目錄"]),
            Directory(self::Directory::Executable),
            false,
            true,
        ),
        Item::Submenu(
            t(["Language", "语言", "語言"]),
            vec![
                action(
                    "English".into(),
                    Language("en"),
                    matches!(language, super::notifications::Language::English),
                    true,
                ),
                action(
                    "简体中文".into(),
                    Language("zh-Hans"),
                    matches!(language, super::notifications::Language::Simplified),
                    true,
                ),
                action(
                    "繁體中文".into(),
                    Language("zh-Hant"),
                    matches!(language, super::notifications::Language::Traditional),
                    true,
                ),
            ],
        ),
        Item::Separator,
        action(
            t(["Debug logging", "调试日志", "除錯日誌"]),
            Debug,
            snapshot.debug,
            true,
        ),
        action(
            t(["Synchronize user data", "同步用户数据", "同步使用者資料"]),
            Sync,
            false,
            !snapshot.busy,
        ),
        action(
            t(["Redeploy", "重新部署", "重新部署"]),
            Deploy,
            false,
            !snapshot.busy,
        ),
        action(
            t(["Restart UI", "重启 UI", "重新啟動 UI"]),
            RestartUi,
            false,
            true,
        ),
        action(
            t(["Restart application", "重启整个程序", "重新啟動程式"]),
            RestartHost,
            false,
            !snapshot.busy,
        ),
        action(t(["Quit", "退出", "結束"]), Quit, false, true),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn snapshot() -> Snapshot {
        Snapshot {
            backends: ["legacy", "win10", "abc", "eleven"]
                .map(|id| crate::protocol::view::BackendEntry {
                    id: id.into(),
                    name: id.into(),
                    available: true,
                    error: None,
                })
                .into(),
            enabled: true,
            busy: false,
            debug: false,
            language: "en".into(),
            position: PositionMode::Auto,
            backend: "legacy".into(),
            schema: "test".into(),
            schemas: vec![("test".into(), "Test & scheme".into())],
            options: vec![
                OptionSwitch {
                    name: "ascii_mode".into(),
                    label: "English".into(),
                    checked: true,
                    group: None,
                },
                OptionSwitch {
                    name: "a".into(),
                    label: "A".into(),
                    checked: false,
                    group: Some(1),
                },
            ],
        }
    }
    fn flatten(items: &[Item]) -> Vec<(&Command, bool, bool)> {
        let mut out = Vec::new();
        for item in items {
            match item {
                Item::Action {
                    command,
                    checked,
                    enabled,
                    ..
                } => out.push((command, *checked, *enabled)),
                Item::Submenu(_, children) => out.extend(flatten(children)),
                Item::Separator => {}
            }
        }
        out
    }
    #[test]
    fn backend_groups_sort_by_name_and_preserve_state() {
        let mut snapshot = snapshot();
        snapshot.backend = "lua:a".into();
        snapshot.backends = [
            ("web:z", "zebra"),
            ("win10", "Windows 10"),
            ("wasm:b", "alpha"),
            ("legacy", "Legacy"),
            ("lua:a", "Alpha"),
            ("abc", "ABC"),
            ("invalid:6", "Broken"),
        ]
        .map(|(id, name)| crate::protocol::view::BackendEntry {
            id: id.into(),
            name: name.into(),
            available: id != "invalid:6",
            error: (id == "invalid:6").then(|| "bad manifest".into()),
        })
        .into();
        let menu = backend_items(&snapshot);
        let order: Vec<_> = menu
            .iter()
            .map(|item| match item {
                Item::Separator => "|",
                Item::Action {
                    command: Command::Backend(id),
                    ..
                } => id.as_str(),
                Item::Action {
                    command: Command::RefreshBackends,
                    ..
                } => "refresh",
                _ => panic!("unexpected backend menu item"),
            })
            .collect();
        assert_eq!(
            order,
            [
                "abc",
                "legacy",
                "win10",
                "|",
                "lua:a",
                "wasm:b",
                "invalid:6",
                "web:z",
                "|",
                "refresh"
            ]
        );
        assert!(flatten(&menu).iter().any(|(command, checked, enabled)| {
            **command == Command::Backend("lua:a".into()) && *checked && *enabled
        }));
        assert!(menu.iter().any(|item| matches!(item,
            Item::Action { text, enabled: false, checked: false, .. }
                if text == "Broken (bad manifest)"
        )));
        // Sorting is presentation-only, not a mutation of the received snapshot.
        assert_eq!(snapshot.backends[0].id, "web:z");
    }

    #[test]
    fn backend_groups_do_not_add_empty_group_separators() {
        for ids in [vec![], vec!["legacy"], vec!["lua:only"]] {
            let mut snapshot = snapshot();
            snapshot.backends.clear();
            snapshot
                .backends
                .extend(ids.iter().map(|id| crate::protocol::view::BackendEntry {
                    id: (*id).into(),
                    name: (*id).into(),
                    available: true,
                    error: None,
                }));
            let menu = backend_items(&snapshot);
            assert!(!matches!(menu.first(), Some(Item::Separator)));
            assert_eq!(
                menu.iter()
                    .filter(|item| matches!(item, Item::Separator))
                    .count(),
                usize::from(!ids.is_empty())
            );
            assert!(matches!(
                menu.last(),
                Some(Item::Action {
                    command: Command::RefreshBackends,
                    ..
                })
            ));
        }
    }

    #[test]
    fn menu_snapshot_contains_all_actions_checked_state_and_gates_engine_work_during_maintenance() {
        let mut snapshot = snapshot();
        let menu = items(&snapshot);
        let actions = flatten(&menu);
        for command in [
            Command::Enable,
            Command::Sync,
            Command::Deploy,
            Command::RestartUi,
            Command::RestartHost,
            Command::Quit,
            Command::Debug,
            Command::Directory(Directory::Logs),
            Command::Directory(Directory::Shared),
            Command::Directory(Directory::User),
            Command::Directory(Directory::Executable),
            Command::Language("en"),
            Command::Backend("legacy".into()),
            Command::Backend("win10".into()),
            Command::Backend("abc".into()),
        ] {
            assert!(
                actions.iter().any(|(item, _, _)| **item == command),
                "{command:?}"
            );
        }
        assert!(actions.iter().any(|(item, checked, enabled)| **item
            == Command::Position(PositionMode::Auto)
            && *checked
            && *enabled));
        assert!(actions.iter().any(
            |(item, checked, _)| matches!(item, Command::Schema(id) if id == "test") && *checked
        ));
        assert!(
            actions
                .iter()
                .any(|(item, checked, _)| **item == Command::Backend("legacy".into()) && *checked)
        );
        snapshot.busy = true;
        let menu = items(&snapshot);
        for (command, _, enabled) in flatten(&menu) {
            if matches!(
                command,
                Command::Enable
                    | Command::Sync
                    | Command::Deploy
                    | Command::Schema(_)
                    | Command::Option { .. }
                    | Command::RestartHost
            ) {
                assert!(!enabled, "{command:?}");
            }
        }
        assert_ne!(
            text("en", ["e", "s", "t"]),
            text("zh-Hant", ["e", "s", "t"])
        );
        assert_eq!(text("zh-CN", ["e", "s", "t"]), "s");
    }
}
