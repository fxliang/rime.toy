use cpui::{App, Options, Ui};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    settings: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    key: String,
    title: String,
    reload: String,
    kind: Kind,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Kind {
    Boolean {
        default: bool,
    },
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
    },
    Text {
        default: String,
    },
    Enum {
        default: String,
        values: Vec<String>,
    },
}

enum Value {
    Boolean(bool),
    Number(f64),
    Text(String),
    Enum(usize),
}

impl Field {
    fn initial(&self) -> Value {
        match &self.kind {
            Kind::Boolean { default } => Value::Boolean(*default),
            Kind::Number { default, .. } => Value::Number(*default),
            Kind::Text { default } => Value::Text(default.clone()),
            Kind::Enum { default, values } => {
                Value::Enum(values.iter().position(|v| v == default).unwrap_or(0))
            }
        }
    }
}

struct Settings {
    manifest: Manifest,
    values: Vec<Value>,
    status: String,
    input_probe: String,
    output: PathBuf,
}

impl Settings {
    fn export(&self) -> Result<(), Box<dyn std::error::Error>> {
        let mut fields = toml::map::Map::new();
        for (field, value) in self.manifest.settings.iter().zip(&self.values) {
            let value = match (&field.kind, value) {
                (_, Value::Boolean(v)) => toml::Value::Boolean(*v),
                (_, Value::Number(v)) => toml::Value::Float(*v),
                (_, Value::Text(v)) => toml::Value::String(v.clone()),
                (Kind::Enum { values, .. }, Value::Enum(index)) => {
                    toml::Value::String(values[*index].clone())
                }
                _ => return Err("field/value mismatch".into()),
            };
            fields.insert(field.key.clone(), value);
        }
        let id = format!("lua:{}", self.manifest.id);
        let data = toml::Value::Table(toml::map::Map::from_iter([
            ("backend".into(), toml::Value::String(id.clone())),
            (
                "backends".into(),
                toml::Value::Table(toml::map::Map::from_iter([(
                    id,
                    toml::Value::Table(fields),
                )])),
            ),
        ]));
        if let Some(parent) = self.output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.output, toml::to_string_pretty(&data)?)?;
        Ok(())
    }
}

impl App for Settings {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.scroll().fill().p(24).gap(14).children(|ui| {
            ui.heading("rime.toy · CPUI 设置试验");
            ui.text(&self.manifest.name);
            ui.text("读取插件清单生成表单；导出到测试文件，不修改运行配置。")
                .muted();
            for (field, value) in self.manifest.settings.iter().zip(&mut self.values) {
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.text(&field.title);
                    match (&field.kind, value) {
                        (_, Value::Boolean(v)) => {
                            ui.checkbox(v, &field.key);
                        }
                        (Kind::Number { min, max, step, .. }, Value::Number(v)) => {
                            ui.number_input(v, *min..=*max)
                                .step(*step)
                                .w(220)
                                .aria_label(&field.title);
                        }
                        (_, Value::Text(v)) => {
                            ui.text_input(v).w_fill().aria_label(&field.title);
                        }
                        (Kind::Enum { values, .. }, Value::Enum(v)) => {
                            let labels: Vec<(usize, &str)> = values
                                .iter()
                                .enumerate()
                                .map(|(index, label)| (index, label.as_str()))
                                .collect();
                            ui.select(v, &labels).w_fill().aria_label(&field.title);
                        }
                        _ => {}
                    }
                    if field.reload == "restart_ui" {
                        ui.text("正式应用此项需要重启 UI").muted();
                    }
                });
            }
            ui.text("中文输入 / 选区 / 剪贴板测试");
            ui.text_input(&mut self.input_probe)
                .w_fill()
                .aria_label("中文输入测试");
            ui.text(&self.input_probe);
            ui.row().gap(12).children(|ui| {
                if ui.button("恢复默认值").clicked() {
                    self.values = self.manifest.settings.iter().map(Field::initial).collect();
                    self.status = "已恢复表单默认值".into();
                }
                if ui.button("导出测试配置").primary().clicked() {
                    self.status = match self.export() {
                        Ok(()) => format!("已导出：{}", self.output.display()),
                        Err(error) => format!("导出失败：{error}"),
                    };
                }
            });
            ui.text(&self.status).muted();
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest: Manifest = toml::from_str(&std::fs::read_to_string(
        root.join("examples/lua-backends/abc.lua/backend.toml"),
    )?)?;
    let values = manifest.settings.iter().map(Field::initial).collect();
    let settings = Settings {
        manifest,
        values,
        status: String::new(),
        input_probe: "你好，CPUI".into(),
        output: root.join("target/cpui-evaluation/settings-export.toml"),
    };
    if std::env::args().any(|arg| arg == "--export-defaults") {
        return settings.export();
    }
    cpui::run(
        Options::new("rime.toy · CPUI evaluation").size(720, 760),
        settings,
    )?;
    Ok(())
}
