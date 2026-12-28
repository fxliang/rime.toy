#[path = "../../common.rs"]
mod common;

fn render(
    request: rime_toy_ui_sdk::input_method::Request,
) -> Result<rime_toy_ui_sdk::graphics::SceneOutput, String> {
    common::render_scene(request, false)
}

rime_toy_ui_sdk::export_backend!(render, common::pointer_scene);
