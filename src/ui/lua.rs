//! Bounded Lua execution and read-only graphics services.
//!
//! Input and environment tables are opaque to this layer. Input-method model,
//! action, and display policy belong to the backend calling this runtime.
use super::render::{PlatformServices, RendererServices, TextLayoutRequest};
use mlua::{Function, HookTriggers, Lua, LuaSerdeExt, Value, VmState};
use serde_json::Value as JsonValue;
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
};

type Error = Box<dyn std::error::Error>;
const INSTRUCTION_BUDGET: usize = 2_000_000;
const MAX_SOURCE: usize = 1024 * 1024;

pub struct LuaRuntime {
    lua: Lua,
    budget: Rc<RefCell<usize>>,
    service_calls: Rc<Cell<usize>>,
}

impl LuaRuntime {
    pub fn load(path: &Path, services: Rc<dyn RendererServices>) -> Result<Self, Error> {
        Self::from_source(
            &std::fs::read_to_string(path)?,
            &path.to_string_lossy(),
            services,
        )
    }

    pub fn load_with_platform(
        path: &Path,
        services: Rc<dyn RendererServices>,
        platform: Rc<dyn PlatformServices>,
    ) -> Result<Self, Error> {
        Self::source_with_platform(
            &std::fs::read_to_string(path)?,
            &path.to_string_lossy(),
            services,
            Some(platform),
        )
    }

    fn from_source(
        source: &str,
        name: &str,
        services: Rc<dyn RendererServices>,
    ) -> Result<Self, Error> {
        Self::source_with_platform(source, name, services, None)
    }

    fn source_with_platform(
        source: &str,
        name: &str,
        services: Rc<dyn RendererServices>,
        platform: Option<Rc<dyn PlatformServices>>,
    ) -> Result<Self, Error> {
        if source.len() > MAX_SOURCE {
            return Err("Lua source is too large".into());
        }
        let lua = Lua::new();
        lua.set_memory_limit(16 * 1024 * 1024)?;
        let globals = lua.globals();
        for name in [
            "io", "os", "package", "debug", "dofile", "loadfile", "require",
        ] {
            globals.set(name, Value::Nil)?;
        }
        let budget = Rc::new(RefCell::new(0usize));
        let hook_budget = Rc::clone(&budget);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(1000),
            move |_, _| {
                let mut used = hook_budget.borrow_mut();
                *used += 1000;
                if *used > INSTRUCTION_BUDGET {
                    Err(mlua::Error::RuntimeError(
                        "Lua instruction budget exceeded".into(),
                    ))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )?;
        let renderer = lua.create_table()?;
        let service_calls = Rc::new(Cell::new(0));
        if let Some(native) = platform {
            let calls = service_calls.clone();
            let platform = lua.create_table()?;
            platform.set(
                "environment",
                lua.create_function(move |lua, reference: Value| {
                    service_budget(&calls)?;
                    let reference = if matches!(reference, Value::Nil) {
                        None
                    } else {
                        Some(lua.from_value(reference)?)
                    };
                    lua.to_value(
                        &native
                            .environment(reference)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            globals.set("platform", platform)?;
        }
        let native = Rc::clone(&services);
        let calls = service_calls.clone();
        renderer.set(
            "capabilities",
            lua.create_function(move |lua, ()| {
                service_budget(&calls)?;
                lua.to_value(&native.capabilities().map_err(mlua::Error::external)?)
            })?,
        )?;
        let native = Rc::clone(&services);
        let calls = service_calls.clone();
        renderer.set(
            "surface_capabilities",
            lua.create_function(move |lua, ()| {
                service_budget(&calls)?;
                lua.to_value(
                    &native
                        .surface_capabilities()
                        .map_err(mlua::Error::external)?,
                )
            })?,
        )?;
        let native = Rc::clone(&services);
        let calls = service_calls.clone();
        renderer.set(
            "measure_layout",
            lua.create_function(move |lua, value: Value| {
                service_budget(&calls)?;
                let request: TextLayoutRequest = lua.from_value(value)?;
                request
                    .validate(native.capabilities().map_err(mlua::Error::external)?)
                    .map_err(mlua::Error::external)?;
                lua.to_value(
                    &native
                        .measure_layout(&request)
                        .map_err(mlua::Error::external)?,
                )
            })?,
        )?;
        globals.set("renderer", renderer)?;
        lua.load(source).set_name(name).exec()?;
        let _: Function = globals.get("render")?;
        let _: Function = globals.get("pointer")?;
        Ok(Self {
            lua,
            budget,
            service_calls,
        })
    }

    pub fn render(&self, input: &JsonValue, environment: &JsonValue) -> Result<JsonValue, Error> {
        *self.budget.borrow_mut() = 0;
        self.service_calls.set(0);
        let value: Value = self
            .lua
            .globals()
            .get::<Function>("render")?
            .call((self.lua.to_value(input)?, self.lua.to_value(environment)?))?;
        Ok(self.lua.from_value(value)?)
    }

    pub fn pointer(
        &self,
        input: &JsonValue,
        event: &JsonValue,
        environment: &JsonValue,
    ) -> Result<JsonValue, Error> {
        *self.budget.borrow_mut() = 0;
        self.service_calls.set(0);
        let value: Value = self.lua.globals().get::<Function>("pointer")?.call((
            self.lua.to_value(input)?,
            self.lua.to_value(event)?,
            self.lua.to_value(environment)?,
        ))?;
        Ok(self.lua.from_value(value)?)
    }

    #[cfg(test)]
    pub(crate) fn exec(&self, source: &str) -> Result<(), Error> {
        self.lua.load(source).exec()?;
        Ok(())
    }
}

fn service_budget(calls: &Cell<usize>) -> mlua::Result<()> {
    let count = calls.get() + 1;
    calls.set(count);
    if count > 512 {
        Err(mlua::Error::RuntimeError(
            "native service budget exceeded".into(),
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::{RecordingRenderer, RendererServiceAdapter};
    use serde_json::json;

    #[test]
    fn arbitrary_payloads_and_graphics_calls_need_no_input_method_model() {
        let renderer = Rc::new(RefCell::new(RecordingRenderer::default()));
        let runtime = LuaRuntime::from_source(
            r#"
            function render(input, environment)
                local m = renderer.measure_layout {text = input.caption,
                    font = {family = "Arial", point_size = 12}}
                return {payload = input, environment = environment, width = m.width}
            end
            function pointer(input, event, environment)
                return {payload = input, event = event, environment = environment}
            end
            "#,
            "opaque graphics client",
            Rc::new(RendererServiceAdapter::new(&renderer)),
        )
        .unwrap();
        let payload = json!({"caption": "diagram", "shapes": [{"radius": 4}]});
        let environment = json!({"viewport": [640, 480]});
        let frame = runtime.render(&payload, &environment).unwrap();
        assert_eq!(frame["payload"], payload);
        assert_eq!(frame["environment"], environment);
        assert!(frame["width"].as_f64().unwrap() > 0.0);
        let event = json!({"kind": "move", "surface": 7, "x": 4, "y": 9});
        let reply = runtime.pointer(&payload, &event, &environment).unwrap();
        assert_eq!(reply["payload"], payload);
        assert_eq!(reply["event"], event);
    }

    #[test]
    fn runtime_still_bounds_execution_and_removes_external_services() {
        let renderer = Rc::new(RefCell::new(RecordingRenderer::default()));
        let runtime = LuaRuntime::from_source(
            "assert(io == nil and os == nil and require == nil); function render() while true do end end; function pointer() return {} end",
            "bounded script",
            Rc::new(RendererServiceAdapter::new(&renderer)),
        ).unwrap();
        let error = runtime.render(&json!({}), &json!({})).unwrap_err();
        assert!(error.to_string().contains("instruction budget exceeded"));
    }

    #[test]
    fn every_graphics_service_counts_toward_the_callback_budget() {
        let renderer = Rc::new(RefCell::new(RecordingRenderer::default()));
        for service in ["capabilities", "surface_capabilities"] {
            let runtime = LuaRuntime::from_source(
                &format!(
                    "function render() for i=1,512 do renderer.{service}() end return {{}} end \
                     function pointer() for i=1,513 do renderer.{service}() end return {{}} end"
                ),
                "service budget",
                Rc::new(RendererServiceAdapter::new(&renderer)),
            )
            .unwrap();
            for _ in 0..2 {
                runtime.render(&json!({}), &json!({})).unwrap();
                let error = runtime
                    .pointer(&json!({}), &json!({}), &json!({}))
                    .unwrap_err();
                assert!(error.to_string().contains("native service budget exceeded"));
            }
        }
    }
}
