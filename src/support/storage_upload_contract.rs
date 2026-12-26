use anyhow::{Context as _, Result};
use serde_json::Value;

// Storage 3.2 publishes LIDL names. The third argument explicitly selects
// whether an uploaded file is advertised and served to peers.
pub(crate) const STORAGE_UPLOAD_METHOD: &str = "uploadUrl";
pub(crate) const STORAGE_UPLOAD_SIGNATURE: &str = "uploadUrl(tstr,int,bool)";
pub(crate) const STORAGE_UPLOAD_CANCEL_METHOD: &str = "uploadCancel";
pub(crate) const STORAGE_UPLOAD_DONE_EVENT: &str = "storageUploadDone";

pub(crate) fn validate_storage_upload_interface(methods: &Value, events: &Value) -> Result<()> {
    let methods = methods
        .as_array()
        .context("Storage module method metadata is not an array")?;
    let events = events
        .as_array()
        .context("Storage module event metadata is not an array")?;
    for (name, signature) in [
        (STORAGE_UPLOAD_METHOD, STORAGE_UPLOAD_SIGNATURE),
        (STORAGE_UPLOAD_CANCEL_METHOD, "uploadCancel(tstr)"),
    ] {
        anyhow::ensure!(
            methods.iter().any(|method| {
                method.get("name").and_then(Value::as_str) == Some(name)
                    && method.get("signature").and_then(Value::as_str) == Some(signature)
                    && method.get("isInvokable").and_then(Value::as_bool) == Some(true)
                    && method
                        .get("type")
                        .and_then(Value::as_str)
                        .is_none_or(|kind| kind == "method")
            }),
            "Storage module does not expose exact method `{signature}`"
        );
    }
    anyhow::ensure!(
        events.iter().any(|event| {
            event.get("name").and_then(Value::as_str) == Some(STORAGE_UPLOAD_DONE_EVENT)
                && event.get("signature").and_then(Value::as_str) == Some("storageUploadDone(tstr)")
                && event
                    .get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|kind| kind == "event")
        }),
        "Storage module does not expose exact event `storageUploadDone(tstr)`"
    );
    Ok(())
}
