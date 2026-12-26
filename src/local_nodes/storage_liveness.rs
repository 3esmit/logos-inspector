//! The Storage module's boolean status is only a liveness observation.
//! It cannot establish context ownership or authorize a lifecycle action.

use serde_json::Value;

use super::LocalNodeStatus;
use crate::{modules::logos_core::normalize_module_call_value, source_routing::storage::module_id};

pub(super) const METHOD: &str = "isRunning";

pub(super) fn supported(metadata: &Value) -> bool {
    if metadata.get("name").is_some_and(|name| name != module_id()) {
        return false;
    }
    let Some(methods) = metadata.get("methods").and_then(Value::as_array) else {
        return false;
    };
    // Never replace a failed or incompatible lifecycle response with a bool.
    if methods.iter().any(|method| {
        matches!(
            method.get("name").and_then(Value::as_str),
            Some("nodeStatus" | "lifecycleStatus")
        )
    }) {
        return false;
    }
    methods.iter().any(|method| {
        method.get("name").and_then(Value::as_str) == Some(METHOD)
            && method.get("signature").and_then(Value::as_str) == Some("isRunning()")
            && method
                .get("isInvokable")
                .is_none_or(|flag| flag.as_bool() == Some(true))
    })
}

pub(super) fn running(value: Value) -> Option<bool> {
    normalize_module_call_value(module_id(), METHOD, value)
        .ok()?
        .as_bool()
}

pub(super) fn project(node: &mut LocalNodeStatus, running: bool) {
    // A false response is also possible before init or after destroy.
    node.install_state = if running {
        "installed"
    } else {
        "needs_configuration"
    }
    .to_owned();
    node.run_state = if running { "running" } else { "stopped" }.to_owned();
    node.available_actions.clear();
    node.detail = if running {
        "Storage is running. This module provides read-only status."
    } else {
        "Storage is not running. This module provides read-only status and cannot confirm initialization."
    }.to_owned();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn boolean_status_requires_an_invokable_method_and_no_lifecycle_api() {
        let method = json!({"name":METHOD, "signature":"isRunning()", "isInvokable":true});
        assert!(supported(&json!({"name":module_id(), "methods":[method]})));
        for other in ["nodeStatus", "lifecycleStatus"] {
            assert!(!supported(&json!({"methods":[method, {"name":other}]})));
        }
        assert!(!supported(&json!({"name":"other", "methods":[method]})));
        assert!(!supported(
            &json!({"methods":[{"name":METHOD,"signature":"isRunning(tstr)"}]})
        ));
        assert!(!supported(
            &json!({"methods":[{"name":METHOD,"signature":"isRunning()","isInvokable":false}]})
        ));
    }

    #[test]
    fn storage_requires_an_actual_boolean_in_a_successful_reply() {
        assert_eq!(running(json!(true)), Some(true));
        assert_eq!(
            running(json!({"status":"ok","result":{"success":true,"value":false}})),
            Some(false)
        );
        for bad in [
            json!("true"),
            json!(1),
            json!(null),
            json!({"running":true}),
            json!({"success":false, "value":true}),
        ] {
            assert_eq!(running(bad), None);
        }
    }
}
