//! Input-method data projection shared by scripted backends.
use crate::protocol::model::UiModel;

/// Preserve logical fields and text ranges; expose resource keys instead of paths.
pub(crate) fn snapshot(model: &UiModel) -> Result<serde_json::Value, serde_json::Error> {
    let mut value = serde_json::to_value(model)?;
    value["schema_icons"] = serde_json::json!({
        "generation": model.schema_icons.generation,
        "chinese": "status:Chinese", "ascii": "status:Ascii",
        "full": "status:Full", "half": "status:Half", "reload": "status:Reload",
    });
    Ok(value)
}
