#[path = "../../common.rs"]
mod common;

fn render(request: rime_toy_ui_sdk::Request) -> Result<rime_toy_ui_sdk::Frame, String> {
    common::render(request, false)
}

rime_toy_ui_sdk::export_backend!(render, common::pointer);
