# Lua UI backend

Lua backend runs in the UI process and exchanges ordinary Lua tables with the
host. It cannot access HWND, the renderer, Rime, IPC, files, or the network.
WASM remains the backend for untrusted third-party plugins.

Packages use `runtime = "lua"`:

```text
backend/
  example.lua/
    backend.toml
    backend.lua
```

The script defines:

```lua
function render(model, context) end
function pointer(model, event, context) end
```

`model` contains `revision`, `preedit`, `auxiliary`, `candidates`,
`highlighted`, `page`, `total_pages`, `disabled`, and `font_point`.
`context` contains the workspace size, dark mode, and font size.
`measure_text(request)` returns text width.

`render` returns a table containing `width`, `height`, `background`, `nodes`,
and `hits`. Nodes use `kind = "fill"`, `"text"`, or `"shadow"`;
actions use `{kind = "select", index = n}` or
`{kind = "page", down = boolean}`. The host validates geometry, node counts,
candidate indices, and actions again.

The project build script enables Lua by default, including its embedded Lua 5.4
runtime. GitHub release ZIPs include `backend/example.lua/backend.toml` and
`backend.lua`; users can select `lua:example.lua` from the backend menu after
extracting the package, without installing Lua separately.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass `
  -File scripts/build.ps1 -Release `
  -Target x86_64-pc-windows-msvc
```

WASM reuse/skip options and verification results are documented in
[Build validation](build-validation.md). `-UiFeatures ui-runtime` explicitly
opts out of Lua support.

Lua source is limited to 1 MiB. The host removes filesystem, process,
package, and debug libraries and stops scripts that exceed the instruction
budget. This is a trusted local scripting backend, not a security sandbox.
