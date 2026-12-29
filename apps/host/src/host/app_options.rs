//! Reversible, entry-time boolean Rime overrides. No UI styles or OS calls.
use crate::protocol::rime::{RimePort, RimePortError, RimeRequest, RimeResponse};
use std::collections::{BTreeMap, VecDeque};

enum Step {
    Restore(String, bool),
    Apply(String, bool),
}

#[derive(Default)]
pub(super) struct ApplicationOptions {
    rules: BTreeMap<String, BTreeMap<String, bool>>,
    application: Option<String>,
    schema: String,
    saved: BTreeMap<String, bool>,
    plan: Option<VecDeque<Step>>,
    dirty: bool,
}

impl ApplicationOptions {
    pub(super) fn replace_rules(&mut self, rules: BTreeMap<String, BTreeMap<String, bool>>) {
        if self.rules != rules {
            self.rules = rules;
            self.reapply();
        }
    }
    #[cfg(test)]
    pub(super) fn new(rules: BTreeMap<String, BTreeMap<String, bool>>) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }
    pub(super) fn select(&mut self, application: Option<String>) {
        if self.application != application {
            self.application = application;
            self.plan = None;
            self.dirty = true;
        }
    }
    pub(super) fn new_session(&mut self) {
        self.saved.clear();
        self.reapply();
    }
    pub(super) fn reapply(&mut self) {
        self.plan = None;
        self.dirty = true;
    }
    pub(super) fn schema(&mut self, schema: &str) {
        if self.schema != schema {
            self.schema = schema.into();
            self.reapply();
        }
    }
    pub(super) fn apply(&mut self, port: &mut impl RimePort) -> Result<bool, RimePortError> {
        if !self.dirty {
            return Ok(false);
        }
        let plan = self.plan.get_or_insert_with(|| {
            let mut plan = VecDeque::new();
            for (name, value) in &self.saved {
                plan.push_back(Step::Restore(name.clone(), *value));
            }
            if let Some(options) = self
                .application
                .as_ref()
                .and_then(|app| self.rules.get(app))
            {
                for (name, value) in options {
                    plan.push_back(Step::Apply(name.clone(), *value));
                }
            }
            plan
        });
        let changed = !plan.is_empty();
        while let Some(step) = plan.front() {
            let (name, value) = match step {
                Step::Restore(name, value) => (name, value),
                Step::Apply(name, value) => {
                    if !self.saved.contains_key(name) {
                        let RimeResponse::Bool(original) =
                            port.request(RimeRequest::GetOption { name: name.clone() })?
                        else {
                            return Err(unexpected());
                        };
                        // Save before attempting SetOption so retries never
                        // capture an already overridden value as the baseline.
                        self.saved.insert(name.clone(), original);
                    }
                    (name, value)
                }
            };
            match port.request(RimeRequest::SetOption {
                name: name.clone(),
                enabled: *value,
            })? {
                RimeResponse::Unit | RimeResponse::Bool(true) => {}
                _ => return Err(unexpected()),
            }
            if matches!(step, Step::Restore(..)) {
                self.saved.remove(name);
            }
            plan.pop_front();
        }
        self.plan = None;
        self.dirty = false;
        Ok(changed)
    }
}

fn unexpected() -> RimePortError {
    RimePortError {
        message: "unexpected app_options engine response".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Engine {
        options: BTreeMap<String, bool>,
        calls: Vec<RimeRequest>,
        fail_set: bool,
    }
    impl RimePort for Engine {
        fn request(&mut self, request: RimeRequest) -> Result<RimeResponse, RimePortError> {
            self.calls.push(request.clone());
            match request {
                RimeRequest::GetOption { name } => Ok(RimeResponse::Bool(
                    *self.options.get(&name).unwrap_or(&false),
                )),
                RimeRequest::SetOption { name, enabled } => {
                    if self.fail_set {
                        return Err(RimePortError {
                            message: "temporary set failure".into(),
                        });
                    }
                    self.options.insert(name, enabled);
                    Ok(RimeResponse::Unit)
                }
                _ => panic!("unexpected policy request"),
            }
        }
    }
    fn rules() -> BTreeMap<String, BTreeMap<String, bool>> {
        BTreeMap::from([
            (
                "terminal.exe".into(),
                BTreeMap::from([("ascii_mode".into(), true)]),
            ),
            (
                "editor.exe".into(),
                BTreeMap::from([("full_shape".into(), true)]),
            ),
        ])
    }

    #[test]
    fn live_rule_replacement_and_removal_restore_original_values_even_after_failed_set() {
        let mut policy = ApplicationOptions::new(rules());
        let mut engine = Engine::default();
        policy.select(Some("terminal.exe".into()));
        policy.apply(&mut engine).unwrap();
        policy.replace_rules(BTreeMap::from([(
            "terminal.exe".into(),
            BTreeMap::from([("full_shape".into(), true)]),
        )]));
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"] && engine.options["full_shape"]);
        policy.replace_rules(BTreeMap::new());
        engine.fail_set = true;
        assert!(policy.apply(&mut engine).is_err());
        engine.fail_set = false;
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["full_shape"]);
        policy.replace_rules(rules());
        engine.fail_set = true;
        assert!(policy.apply(&mut engine).is_err());
        policy.replace_rules(BTreeMap::new());
        engine.fail_set = false;
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"]);
        assert!(policy.saved.is_empty());
    }
    #[test]
    fn options_restore_entry_values_across_applications_and_keep_manual_changes_until_reentry() {
        let mut policy = ApplicationOptions::new(rules());
        let mut engine = Engine::default();
        policy.select(Some("terminal.exe".into()));
        assert!(policy.apply(&mut engine).unwrap());
        assert!(engine.options["ascii_mode"]);
        // Same executable/focus moves do not force the configured value again.
        engine.options.insert("ascii_mode".into(), false);
        let calls = engine.calls.len();
        policy.select(Some("terminal.exe".into()));
        assert!(!policy.apply(&mut engine).unwrap());
        assert_eq!(engine.calls.len(), calls);
        policy.select(Some("editor.exe".into()));
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"] && engine.options["full_shape"]);
        policy.select(None);
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"] && !engine.options["full_shape"]);
        // Outside an override, a user's choice becomes the next baseline.
        engine.options.insert("ascii_mode".into(), true);
        policy.select(Some("terminal.exe".into()));
        policy.apply(&mut engine).unwrap();
        policy.select(Some("unmatched.exe".into()));
        policy.apply(&mut engine).unwrap();
        assert!(engine.options["ascii_mode"]);
    }
    #[test]
    fn failed_sets_and_restores_retry_without_losing_baselines_or_pending_application() {
        let mut policy = ApplicationOptions::new(rules());
        let mut engine = Engine {
            fail_set: true,
            ..Default::default()
        };
        policy.select(Some("terminal.exe".into()));
        assert!(policy.apply(&mut engine).is_err());
        engine.fail_set = false;
        policy.apply(&mut engine).unwrap();
        assert!(engine.options["ascii_mode"]);
        engine.fail_set = true;
        policy.select(Some("editor.exe".into()));
        assert!(policy.apply(&mut engine).is_err());
        // A second transition supersedes the unfinished one but restores all
        // values already touched by it before applying anything else.
        policy.select(None);
        engine.fail_set = false;
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"]);
        assert!(!engine.options.contains_key("full_shape"));
    }
    #[test]
    fn schema_reapplication_keeps_entry_snapshot_while_new_session_uses_fresh_defaults() {
        let mut policy = ApplicationOptions::new(rules());
        let mut engine = Engine::default();
        policy.schema("one");
        policy.select(Some("terminal.exe".into()));
        policy.apply(&mut engine).unwrap();
        policy.schema("two");
        policy.apply(&mut engine).unwrap();
        assert!(engine.options["ascii_mode"]);
        policy.select(None);
        policy.apply(&mut engine).unwrap();
        assert!(!engine.options["ascii_mode"]);
        policy.select(Some("terminal.exe".into()));
        policy.apply(&mut engine).unwrap();
        engine.options.insert("ascii_mode".into(), true);
        policy.new_session();
        policy.apply(&mut engine).unwrap();
        policy.select(None);
        policy.apply(&mut engine).unwrap();
        assert!(engine.options["ascii_mode"]);
    }
}
