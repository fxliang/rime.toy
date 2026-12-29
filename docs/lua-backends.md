# Lua UI backend

Lua backend runs in the UI process. It decides layout, style and gestures,
then returns the public scene contract shared with native and WASM backends.
See [Graphics contract](graphics-contract.md) for scene examples, services,
resources and limits.

Packages declare `runtime = "lua"`, `abi_version = 2` and a package-local module:

```text
backend/
  example.lua/
    backend.toml
    backend.lua
```

The script must define both entry points:

```lua
function render(model, context)
    return {surfaces = {}}
end

function pointer(model, event, context)
    return {}
end
```

`model` is the complete logical UiModel: revision, context, status, application,
positions, panel_position and schema_icons. Preedit is accessed through
`model.context.preedit.value`; its cursor and highlight use UTF-8 byte offsets.
Candidates, highlighted, page and total_pages belong to `model.context`.
Auxiliary kinds retain the model enum spelling (`AsciiMode`, `FullShape`,
`Option`, `Deploying`). Local icon paths are replaced with controlled resource keys.

`context` contains manifest-validated `settings`, `max_width`, `max_height` in
DIPs, `dark` and `environment`. Environment contains scale, anchor and work_area;
rectangles use physical screen pixels, including negative monitor coordinates.
The shell queries the model anchor's monitor, or the cursor when no anchor exists.
Scripts can query another reference through `platform.environment(reference)`.

Graphics services are `renderer.capabilities()`,
`renderer.surface_capabilities()` and `renderer.measure_layout(request)`.
Measurement uses the common TextLayoutRequest, FontSpec and TextMetrics.
The weak service adapter does not transfer renderer ownership to the backend.
Scripts cannot access HWND, native graphics objects, the engine, IPC, files or
the network. The runtime only executes opaque tables; model/action adaptation
belongs to `crates/ui/src/backends/lua/`.

`render` directly returns SceneOutput. Each surface contains id, scene and
presentation. Use `"main"` or `{custom = n}` for an ID. Empty surfaces hides all
windows; removed custom IDs release their windows. Whole outputs are validated
before replacement. HWND Direct2D and DirectComposition are available; unsupported
capabilities produce errors.

Pointer events contain surface, kind, x, y and delta. Coordinates are DIPs local
to the originating window. Kinds are press, release, click, move, leave, cancel
and wheel. `pointer` returns optional graphics and action; graphics replaces the
complete SceneOutput, and omission retains it. Actions are
`{kind="select", index=n}`, `{kind="highlight", index=n}`,
`{kind="page", down=boolean}` or `{kind="move", down=boolean}`.
The adapter validates indices and page boundaries. Scripts own hit testing and
explicit actions; there is no automatic action attached to graphics hit regions.

ABI 2 uses this single scene protocol and explicit measurement. Older manifests
are rejected. Update host/UI executables, scripts, manifests and resources
together; restart the UI after replacing the executable.

`examples/lua-backends/example.lua/` demonstrates a candidate panel.
Its manifest defaults to `direct_composition` so pixels outside rounded corners
can remain transparent. `hwnd_direct2d` is still selectable but uses an opaque
window surface. An explicit renderer setting overrides the manifest default.
`examples/lua-backends/abc.lua/` implements classic gray borders, numbered purple
candidates, right-aligned comments, paging buttons, pressed states and preedit
caret. Its input, candidate and mode windows use separate surfaces; placement
flips and clamps to the monitor work area. Only AsciiMode AUX shows the
Chinese/English indicator. Styling and gestures remain entirely in the script.
ABC rejects content taller than the work area. Its highlight_color accepts
`#`, `0x` or `0X` followed by 3/4/6/8 hex digits in RGBA order.

Select a renderer in `rime.toy.ui.toml`:

```toml
backend = "lua:abc.lua"

[backends."lua:abc.lua"]
renderer = "hwnd_direct2d" # or "direct_composition"
font_point = 12
```

The build task includes Lua 5.4 and both packages:

```powershell
cargo xtask build --release --target x86_64-pc-windows-msvc
```

Direct cargo build updates `rime-toy-ui.exe`; the build task also updates the
published `rime.toy.ui.exe` alias and bundled examples in the output directory.
Root user configuration and executables are not overwritten.
See [Build validation](build-validation.md) for reuse/skip options.

Lua source is limited to 1 MiB, VM memory to 16 MiB, and all native services,
including capabilities, to 512 calls per callback. Execution has an instruction
budget. This is a trusted local scripting backend; use WASM for untrusted plugins.
Real application focus, mixed DPI and prolonged hot reload require desktop
acceptance beyond automated renderer tests.
