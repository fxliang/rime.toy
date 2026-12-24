//! Read schema switches and persist only explicit menu choices in save_options.
use super::{EngineError, RimeEngine};
use crate::protocol::rime::OptionSwitch;
use librime_sys::{RimeConfig, rime_api_call, rime_struct_new};
use std::ffi::{CStr, CString};

struct Config(RimeConfig);
impl Drop for Config {
    fn drop(&mut self) {
        rime_api_call!(config_close, &mut self.0);
    }
}
impl Config {
    fn schema(id: &str) -> Option<Self> {
        let id = CString::new(id).ok()?;
        let mut config = rime_struct_new!();
        if rime_api_call!(schema_open, id.as_ptr(), &mut config) != 0 {
            Some(Self(config))
        } else {
            None
        }
    }
    fn open(id: &CStr, user: bool) -> Option<Self> {
        let mut config = rime_struct_new!();
        let ok = if user {
            rime_api_call!(user_config_open, id.as_ptr(), &mut config)
        } else {
            rime_api_call!(config_open, id.as_ptr(), &mut config)
        };
        if ok != 0 { Some(Self(config)) } else { None }
    }
    fn text(&mut self, path: &str) -> Option<String> {
        let key = CString::new(path).ok()?;
        let ptr = rime_api_call!(config_get_cstring, &mut self.0, key.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(
                unsafe { CStr::from_ptr(ptr) }
                    .to_string_lossy()
                    .into_owned(),
            )
        }
    }
    fn size(&mut self, path: &str) -> usize {
        let path = CString::new(path).unwrap();
        rime_api_call!(config_list_size, &mut self.0, path.as_ptr())
    }
}

impl RimeEngine {
    pub fn option_switches(&mut self) -> Vec<OptionSwitch> {
        let Some(id) = self.current_schema() else {
            return Vec::new();
        };
        let Some(mut config) = Config::schema(&id) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for i in 0..config.size("switches") {
            let base = format!("switches/@{i}");
            if let Some(name) = config.text(&format!("{base}/name")) {
                let label = |config: &mut Config, n| {
                    config
                        .text(&format!("{base}/abbrev/@{n}"))
                        .filter(|s| !s.is_empty())
                        .or_else(|| config.text(&format!("{base}/states/@{n}")))
                };
                let text = match (label(&mut config, 0), label(&mut config, 1)) {
                    (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => format!("{a} -> {b}"),
                    _ => name.clone(),
                };
                items.push(OptionSwitch {
                    checked: self.get_option(&name).unwrap_or(false),
                    name,
                    label: text,
                    group: None,
                });
            } else {
                let mut group = Vec::new();
                for n in 0..config.size(&format!("{base}/options")) {
                    if let Some(name) = config.text(&format!("{base}/options/@{n}")) {
                        let label = config
                            .text(&format!("{base}/abbrev/@{n}"))
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                config
                                    .text(&format!("{base}/states/@{n}"))
                                    .filter(|s| !s.is_empty())
                            })
                            .unwrap_or_else(|| name.clone());
                        group.push(OptionSwitch {
                            checked: self.get_option(&name).unwrap_or(false),
                            name,
                            label,
                            group: Some(i),
                        });
                    }
                }
                if !group.iter().any(|item| item.checked)
                    && let Some(first) = group.first_mut()
                {
                    first.checked = true;
                }
                items.extend(group);
            }
        }
        items
    }

    pub fn select_menu_option(&mut self, schema: &str, name: &str) -> Result<(), EngineError> {
        if self.current_schema().as_deref() != Some(schema) {
            return Err(EngineError::InitializationFailed(
                "stale option menu schema",
            ));
        }
        let items = self.option_switches();
        let selected = items
            .iter()
            .find(|item| item.name == name)
            .ok_or(EngineError::InitializationFailed("unknown schema switch"))?;
        let changes: Vec<_> = match selected.group {
            Some(group) => items
                .iter()
                .filter(|item| item.group == Some(group))
                .map(|item| (item.name.clone(), item.name == name))
                .collect(),
            None => vec![(name.to_owned(), !self.get_option(name)?)],
        };
        let mut defaults = Config::open(c"default", false);
        let saved: Vec<_> = defaults
            .as_mut()
            .map(|config| {
                (0..config.size("switcher/save_options"))
                    .filter_map(|i| config.text(&format!("switcher/save_options/@{i}")))
                    .collect()
            })
            .unwrap_or_default();
        let mut user = if changes.iter().any(|(name, _)| saved.contains(name)) {
            Some(
                Config::open(c"user", true)
                    .ok_or(EngineError::InitializationFailed("user_config_open"))?,
            )
        } else {
            None
        };
        for (name, value) in changes {
            self.set_option(&name, value)?;
            if saved.contains(&name)
                && let Some(config) = user.as_mut()
            {
                let path =
                    CString::new(format!("var/option/{name}")).map_err(EngineError::InvalidPath)?;
                if rime_api_call!(
                    config_set_bool,
                    &mut config.0,
                    path.as_ptr(),
                    i32::from(value)
                ) == 0
                {
                    return Err(EngineError::InitializationFailed("persist menu option"));
                }
            }
        }
        Ok(())
    }
}
