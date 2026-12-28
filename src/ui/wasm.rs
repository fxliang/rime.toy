//! Bounded WASM execution with graphics services and opaque message transport.
use super::render::{PlatformServices, RendererServices};
use rime_toy_ui_sdk as sdk;
use serde::{Serialize, de::DeserializeOwned};
use std::rc::Rc;
use wasmi::{
    Caller, Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

type Error = Box<dyn std::error::Error>;
const FUEL: u64 = 5_000_000;

struct State {
    limits: StoreLimits,
    service_calls: usize,
    services: Rc<dyn RendererServices>,
    platform: Rc<dyn PlatformServices>,
}

pub struct Runtime {
    store: Store<State>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    free: TypedFunc<(u32, u32), ()>,
    call: TypedFunc<(u32, u32), u64>,
    pointer: TypedFunc<(u32, u32), u64>,
    input: Vec<u8>,
    output: Vec<u8>,
}

impl Runtime {
    pub fn load(
        bytes: &[u8],
        services: Rc<dyn RendererServices>,
        platform: Rc<dyn PlatformServices>,
    ) -> Result<Self, Error> {
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("WASM module too large".into());
        }
        let mut config = Config::default();
        config.consume_fuel(true);
        config.enforced_limits(wasmi::EnforcedLimits::strict());
        config.set_max_recursion_depth(256);
        config.set_max_stack_height(1024 * 1024);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes)?;
        let mut store = Store::new(
            &engine,
            State {
                limits: StoreLimitsBuilder::new()
                    .memory_size(16 * 1024 * 1024)
                    .table_elements(1024)
                    .instances(1)
                    .memories(1)
                    .tables(1)
                    .build(),
                service_calls: 0,
                services,
                platform,
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL)?;
        let mut linker = Linker::new(&engine);
        linker.func_wrap(
            "rime_ui_v2",
            "service",
            |mut caller: Caller<'_, State>,
             ptr: u32,
             len: u32,
             output: u32,
             capacity: u32|
             -> i32 {
                let result = (|| -> Result<i32, Error> {
                    if len > 65536 || capacity > 65536 || caller.data().service_calls >= 512 {
                        return Err("service budget exceeded".into());
                    }
                    caller.data_mut().service_calls += 1;
                    let memory = caller
                        .get_export("memory")
                        .and_then(|e| e.into_memory())
                        .ok_or("missing memory")?;
                    let mut input = vec![0; len as usize];
                    memory.read(&caller, ptr as usize, &mut input)?;
                    let request: sdk::services::ServiceRequest = serde_json::from_slice(&input)?;
                    let answer: Result<serde_json::Value, String> = (|| {
                        use sdk::services::ServiceRequest::*;
                        let native = &caller.data().services;
                        let value = match request {
                            Capabilities => serde_json::to_value(native.capabilities()?),
                            SurfaceCapabilities => {
                                serde_json::to_value(native.surface_capabilities()?)
                            }
                            MeasureLayout(request) => {
                                request
                                    .validate(native.capabilities()?)
                                    .map_err(str::to_owned)?;
                                serde_json::to_value(native.measure_layout(&request)?)
                            }
                            Environment(reference) => {
                                serde_json::to_value(caller.data().platform.environment(reference)?)
                            }
                        };
                        value.map_err(|e| e.to_string())
                    })();
                    let bytes = serde_json::to_vec(&answer)?;
                    if bytes.len() > capacity as usize {
                        return Err("service reply exceeds buffer".into());
                    }
                    memory.write(&mut caller, output as usize, &bytes)?;
                    Ok(bytes.len() as i32)
                })();
                result.unwrap_or(-1)
            },
        )?;
        let instance = linker.instantiate_and_start(&mut store, &module)?;
        let abi = instance
            .get_typed_func::<(), u32>(&store, "ui_abi_version")?
            .call(&mut store, ())?;
        if abi != sdk::ABI_VERSION {
            return Err("unsupported WASM ABI; update host and plugins together".into());
        }
        Ok(Self {
            memory: instance
                .get_memory(&store, "memory")
                .ok_or("missing exported memory")?,
            alloc: instance.get_typed_func(&store, "ui_alloc")?,
            free: instance.get_typed_func(&store, "ui_dealloc")?,
            call: instance.get_typed_func(&store, "ui_call")?,
            pointer: instance.get_typed_func(&store, "ui_pointer")?,
            store,
            input: Vec::new(),
            output: Vec::new(),
        })
    }

    pub fn call<I: Serialize, O: DeserializeOwned>(&mut self, request: &I) -> Result<O, Error> {
        self.exchange(request, self.call)
    }
    pub fn pointer<I: Serialize, O: DeserializeOwned>(&mut self, request: &I) -> Result<O, Error> {
        self.exchange(request, self.pointer)
    }
    fn exchange<I: Serialize, O: DeserializeOwned>(
        &mut self,
        request: &I,
        call: TypedFunc<(u32, u32), u64>,
    ) -> Result<O, Error> {
        self.input.clear();
        serde_json::to_writer(&mut self.input, request)?;
        if self.input.len() > sdk::MAX_MESSAGE {
            return Err("WASM request too large".into());
        }
        self.store.set_fuel(FUEL)?;
        self.store.data_mut().service_calls = 0;
        let ptr = self.alloc.call(&mut self.store, self.input.len() as u32)?;
        if ptr == 0 {
            return Err("WASM input allocation failed".into());
        }
        self.memory
            .write(&mut self.store, ptr as usize, &self.input)?;
        let packed = call.call(&mut self.store, (ptr, self.input.len() as u32))?;
        let (reply, len) = (packed as u32, (packed >> 32) as u32);
        if reply == 0 || len as usize > sdk::MAX_MESSAGE {
            return Err("invalid WASM reply buffer".into());
        }
        self.output.resize(len as usize, 0);
        self.memory
            .read(&self.store, reply as usize, &mut self.output)?;
        self.free
            .call(&mut self.store, (ptr, self.input.len() as u32))?;
        self.free.call(&mut self.store, (reply, len))?;
        let result: Result<O, String> = serde_json::from_slice(&self.output)?;
        result.map_err(Into::into)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ui::render::*;
    use serde_json::json;
    pub struct TestServices;
    impl RendererServices for TestServices {
        fn capabilities(&self) -> Result<RendererCapabilities, String> {
            Ok(RecordingRenderer::default().capabilities())
        }
        fn surface_capabilities(&self) -> Result<SurfaceCapabilities, String> {
            Ok(RecordingRenderer::default().surface_capabilities())
        }
        fn measure_layout(&self, r: &TextLayoutRequest) -> Result<TextMetrics, String> {
            Ok(RecordingRenderer::default().measure_layout(r).unwrap())
        }
    }
    impl PlatformServices for TestServices {
        fn environment(&self, reference: Option<Rect>) -> Result<WindowEnvironment, String> {
            Ok(WindowEnvironment {
                scale: 1.0,
                anchor: reference.unwrap_or_default(),
                work_area: Rect {
                    width: 1920.0,
                    height: 1080.0,
                    ..Default::default()
                },
            })
        }
    }
    pub fn load(bytes: &[u8]) -> Result<Runtime, Error> {
        Runtime::load(bytes, Rc::new(TestServices), Rc::new(TestServices))
    }
    pub fn escaped(bytes: &[u8]) -> String {
        bytes.iter().map(|v| format!("\\{v:02x}")).collect()
    }
    pub fn module(body: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module (memory (export "memory") 1)
            (func (export "ui_abi_version") (result i32) i32.const 2)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_pointer") (param i32 i32) (result i64) i64.const 0)
            (func (export "ui_call") (param i32 i32) (result i64) {body}))"#
        ))
        .unwrap()
    }
    #[test]
    fn transports_arbitrary_payloads_without_an_input_method_schema() {
        let payload = json!({"shapes":[{"radius":7}],"operation":"paint"});
        let reply = serde_json::to_vec(&Ok::<_, String>(&payload)).unwrap();
        let bytes = wat::parse_str(format!(
            r#"(module (memory (export "memory") 1)
            (data (i32.const 4096) "{}")
            (func (export "ui_abi_version") (result i32) i32.const 2)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_call") (param i32 i32) (result i64) i64.const {packed})
            (func (export "ui_pointer") (param i32 i32) (result i64) i64.const {packed}))"#,
            escaped(&reply),
            packed = ((reply.len() as u64) << 32) | 4096
        ))
        .unwrap();
        let mut runtime = load(&bytes).unwrap();
        assert_eq!(
            runtime
                .call::<_, serde_json::Value>(&json!({"canvas":3}))
                .unwrap(),
            payload
        );
        assert_eq!(
            runtime
                .pointer::<_, serde_json::Value>(&json!({"surface":9}))
                .unwrap(),
            payload
        );
    }
    #[test]
    fn fuel_bounds_infinite_calls_and_start_functions() {
        let mut runtime = load(&module("(loop $again br $again) i64.const 0")).unwrap();
        assert!(
            runtime
                .call::<_, serde_json::Value>(&json!({}))
                .unwrap_err()
                .to_string()
                .to_lowercase()
                .contains("fuel")
        );
        assert!(
            load(&wat::parse_str("(module (func $s (loop $a br $a)) (start $s))").unwrap())
                .is_err()
        );
    }
    #[test]
    fn rejects_memory_import_reply_and_old_protocol_errors() {
        for bytes in [
            wat::parse_str("(module (memory 257))").unwrap(),
            wat::parse_str(r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)))"#)
                .unwrap(),
            wat::parse_str(r#"(module (import "rime_ui_v1" "measure_text" (func)))"#).unwrap(),
            module("i64.const 8589934591"),
            module("i64.const 9007199254740992"),
        ] {
            if let Ok(mut runtime) = load(&bytes) {
                assert!(runtime.call::<_, serde_json::Value>(&json!({})).is_err());
            }
        }
        let old = String::from_utf8(wasmi_fixture_text()).unwrap();
        assert!(load(&wat::parse_str(old).unwrap()).is_err());
    }
    fn wasmi_fixture_text() -> Vec<u8> {
        br#"(module (memory (export "memory") 1) (func (export "ui_abi_version") (result i32) i32.const 1))"#.to_vec()
    }
}
