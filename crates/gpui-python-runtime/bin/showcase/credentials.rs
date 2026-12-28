//! Minimal macOS Keychain bridge for opaque Python credential references.
//!
//! Secrets are passed directly to Security.framework, never through a shell
//! command or returned over the Python session protocol.

use serde_json::{Value, json};

pub fn handle(arguments: &Value) -> Result<Value, String> {
    let operation = arguments
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("store");
    let reference = arguments
        .get("reference")
        .and_then(Value::as_str)
        .ok_or("credential_store requires reference")?;
    if reference.trim().is_empty() {
        return Err("credential reference must not be empty".into());
    }
    match operation {
        "store" => {
            let secret = arguments
                .get("secret")
                .and_then(Value::as_str)
                .ok_or("credential_store store requires secret")?;
            store(reference, secret)?;
            Ok(json!({"ok": true, "credential_ref": reference}))
        }
        "delete" => {
            delete(reference)?;
            Ok(json!({"ok": true, "credential_ref": reference}))
        }
        "exists" => {
            let present = exists(reference)?;
            Ok(json!({"ok": true, "credential_ref": reference, "exists": present}))
        }
        _ => Err("credential_store operation must be store, delete, or exists".into()),
    }
}

#[cfg(target_os = "macos")]
fn service_name() -> String {
    format!(
        "gpui-toolkit/{}",
        std::env::var("GPUI_TOOLKIT_APP_ID").unwrap_or_else(|_| "gpui-python-runtime".into())
    )
}

#[cfg(target_os = "macos")]
fn store(reference: &str, secret: &str) -> Result<(), String> {
    security_framework::passwords::set_generic_password(
        &service_name(),
        reference,
        secret.as_bytes(),
    )
    .map_err(|error| format!("Keychain store failed ({})", error.code()))
}

#[cfg(target_os = "macos")]
fn delete(reference: &str) -> Result<(), String> {
    const ITEM_NOT_FOUND: i32 = -25300;

    match security_framework::passwords::delete_generic_password(&service_name(), reference) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(format!("Keychain delete failed ({})", error.code())),
    }
}

#[cfg(target_os = "macos")]
fn exists(reference: &str) -> Result<bool, String> {
    const ITEM_NOT_FOUND: i32 = -25300;

    match security_framework::passwords::get_generic_password(&service_name(), reference) {
        Ok(_secret) => Ok(true),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(false),
        Err(error) => Err(format!("Keychain lookup failed ({})", error.code())),
    }
}

#[cfg(not(target_os = "macos"))]
fn store(_: &str, _: &str) -> Result<(), String> {
    Err("credential_store is currently available on macOS only".into())
}
#[cfg(not(target_os = "macos"))]
fn delete(_: &str) -> Result<(), String> {
    Err("credential_store is currently available on macOS only".into())
}
#[cfg(not(target_os = "macos"))]
fn exists(_: &str) -> Result<bool, String> {
    Err("credential_store is currently available on macOS only".into())
}

#[cfg(test)]
mod tests {
    use super::handle;
    use serde_json::json;

    #[test]
    fn rejects_invalid_and_read_requests_before_platform_access() {
        handle(&json!({"operation": "store", "reference": ""})).unwrap_err();
        let read_err = handle(&json!({"operation": "read", "reference": "token"})).unwrap_err();
        assert!(read_err.contains("store, delete, or exists"));
        handle(&json!({"operation": "store", "reference": "token"})).unwrap_err();
        handle(&json!({"operation": "exists", "reference": "   "})).unwrap_err();
    }

    #[test]
    fn exists_probe_returns_presence_metadata_without_secrets() {
        let outcome = handle(&json!({
            "operation": "exists",
            "reference": "gpui-python-runtime-nonexistent-probe"
        }));
        #[cfg(target_os = "macos")]
        {
            if let Ok(value) = outcome {
                assert_eq!(value["ok"], json!(true));
                assert_eq!(
                    value["credential_ref"],
                    json!("gpui-python-runtime-nonexistent-probe")
                );
                assert!(value["exists"].is_boolean());
                assert!(value.get("secret").is_none());
            } else if let Err(error) = outcome {
                assert!(error.contains("Keychain lookup failed"));
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let err = outcome.unwrap_err();
            assert!(err.contains("macOS only"));
        }
    }
}
