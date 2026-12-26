mod common;

use baton::config::{Config, PrivacyConfig, resolve_gateway_keys};
use baton::privacy::{PrivacyEngine, StreamUnmasker, validate_external_rules_file};
use common::TempDir;
use serde_json::json;

#[test]
fn legacy_config_is_migrated_without_exposing_inline_headers() {
    let value = json!({
        "member": {"status": "active", "planId": "pro"},
        "plans": {
            "pro": {"id": "pro", "capabilities": ["api-gateway", "smart-routing"]}
        },
        "providers": [
            {"id": "primary", "models": ["claude-sonnet"], "priority": 10, "weight": 5}
        ],
        "upstreams": {
            "primary": {
                "baseUrl": "http://127.0.0.1:9000/",
                "headers": {"x-secret": "secret-value", "x-custom": "visible"}
            }
        },
        "masking": true
    });
    let config = Config::from_value(value).expect("legacy config accepted");
    assert!(config.privacy.enabled);
    assert_eq!(config.upstreams.len(), 1);
    assert_eq!(
        config.upstreams[0].base_url.as_deref(),
        Some("http://127.0.0.1:9000")
    );
    assert!(config.upstreams[0].legacy_headers.contains_key("x-secret"));
    assert_eq!(
        config.upstreams[0]
            .headers
            .get("x-custom")
            .map(String::as_str),
        Some("visible")
    );
    let serialized = serde_json::to_string(&config).expect("serialize");
    assert!(!serialized.contains("secret-value"));
    assert!(config.entitlements.is_some());
}

#[test]
fn config_validation_fails_closed() {
    let value = json!({
        "schema_version": 1,
        "upstreams": [{
            "id": "bad id",
            "protocol": "openai",
            "base_url": "http://user:pass@127.0.0.1:9000",
            "models": ["m"]
        }]
    });
    assert!(Config::from_value(value).is_err());
    let value = json!({
        "schema_version": 1,
        "upstreams": [{
            "id": "primary",
            "protocol": "openai",
            "base_url": "http://127.0.0.1:9000",
            "models": ["m"],
            "headers": {"authorization": "Bearer hidden"}
        }]
    });
    assert!(Config::from_value(value).is_err());
    let value = json!({"schema_version": 2});
    assert!(Config::from_value(value).is_err());
}

#[test]
fn keyring_credentials_validate_pairing_and_exclusivity() {
    let valid = json!({
        "schema_version": 1,
        "server": {
            "admin_token_keyring_service": "baton",
            "admin_token_keyring_account": "admin",
            "gateway_key_keyring_service": "baton",
            "gateway_key_keyring_account": "gateway"
        },
        "upstreams": [{
            "id": "primary",
            "protocol": "openai",
            "base_url": "http://127.0.0.1:9000",
            "models": ["m"],
            "auth": {
                "keyring_service": "baton",
                "keyring_account": "primary"
            }
        }]
    });
    let config = Config::from_value(valid).expect("keyring config accepted");
    assert_eq!(
        config.upstreams[0].auth.keyring_account.as_deref(),
        Some("primary")
    );
    assert!(!serde_json::to_string(&config).unwrap().contains("password"));

    let unpaired_server = json!({
        "schema_version": 1,
        "server": {"admin_token_keyring_service": "baton"}
    });
    assert_eq!(
        Config::from_value(unpaired_server).unwrap_err().path,
        "server.admin_token_keyring"
    );

    let mixed_upstream = json!({
        "schema_version": 1,
        "upstreams": [{
            "id": "primary",
            "protocol": "openai",
            "base_url": "http://127.0.0.1:9000",
            "models": ["m"],
            "auth": {
                "key_env": "OPENAI_API_KEY",
                "keyring_service": "baton",
                "keyring_account": "primary"
            }
        }]
    });
    assert_eq!(
        Config::from_value(mixed_upstream).unwrap_err().path,
        "upstreams[0].auth"
    );

    let control_char = json!({
        "schema_version": 1,
        "server": {
            "gateway_key_keyring_service": "bad\u{0007}service",
            "gateway_key_keyring_account": "gateway"
        }
    });
    assert_eq!(
        Config::from_value(control_char).unwrap_err().path,
        "server.gateway_key_keyring_service"
    );

    let mixed_admin = json!({
        "schema_version": 1,
        "server": {
            "admin_token_env": "ADMIN_TOKEN",
            "admin_token_keyring_service": "baton",
            "admin_token_keyring_account": "admin"
        }
    });
    assert_eq!(
        Config::from_value(mixed_admin).unwrap_err().path,
        "server.admin_token"
    );

    let mixed_gateway = json!({
        "schema_version": 1,
        "server": {
            "gateway_key_file": "gateway.key",
            "gateway_key_keyring_service": "baton",
            "gateway_key_keyring_account": "gateway"
        }
    });
    assert_eq!(
        Config::from_value(mixed_gateway).unwrap_err().path,
        "server.gateway_key"
    );

    let temp = TempDir::new("gateway-key-empty");
    let empty_keys = temp.write_file("gateway.key", " , \n , ");
    let config = Config::from_value(json!({
        "schema_version": 1,
        "server": {"gateway_key_file": empty_keys}
    }))
    .expect("file reference validates");
    let error = resolve_gateway_keys(&config).expect_err("empty explicit key source must fail");
    assert_eq!(error.code, "CONFIG_SECRET_ERROR");
    assert_eq!(error.path, "server.gateway_key_file");
}

#[test]
fn masking_round_trips_and_hides_original_values() {
    let (engine, warning) = PrivacyEngine::baseline(1024);
    assert!(warning.is_none());
    let mut masker = engine.masker();
    let email = format!("user{}example.com", '@');
    let text = format!("key sk-aaaaaaaaaaaaaaaaaaaaaaaa email {email}");
    let masked = masker.mask_text(&text).expect("mask");
    assert!(!masked.contains("sk-aaaa"));
    assert!(!masked.contains(&email));
    assert!(masked.contains("{{BATON_API_KEY_"));
    assert_eq!(masker.unmask_text(&masked), text);
    assert_eq!(masker.stats().get("API_KEY"), Some(&1));
    assert_eq!(masker.stats().get("EMAIL"), Some(&1));
    let mut value = json!({"text": text, "nested": [text]});
    masker.mask_json(&mut value).expect("mask json");
    assert!(!value.to_string().contains("sk-aaaa"));
    masker.unmask_json(&mut value);
    assert_eq!(value["text"], text.as_str());
    assert_eq!(value["nested"][0], text.as_str());
}

#[test]
fn capacity_is_bounded_fail_closed() {
    let (engine, _) = PrivacyEngine::baseline(1);
    let mut masker = engine.masker();
    let first_mail = format!("a{}example.com", '@');
    let second_mail = format!("b{}example.com", '@');
    let first = masker.mask_text(&first_mail).expect("first");
    assert!(first.contains("{{BATON_EMAIL_"));
    assert!(masker.mask_text(&second_mail).is_err());
}

#[test]
fn invalid_external_rules_fall_back_to_baseline() {
    let temp = TempDir::new("privacy");
    let path = temp.write_file("rules.json", "{ invalid");
    let config = PrivacyConfig {
        enabled: true,
        external_rules_file: Some(path.clone()),
        ..PrivacyConfig::default()
    };
    let (engine, warning) = PrivacyEngine::load(&config, 1024);
    assert!(warning.is_some());
    assert_eq!(engine.version(), "2026.12.1");
    assert!(validate_external_rules_file(&path).is_err());
}

#[test]
fn streaming_unmask_handles_split_placeholders() {
    let (engine, _) = PrivacyEngine::baseline(1024);
    let mut masker = engine.masker();
    let secret = "sk-aaaaaaaaaaaaaaaaaaaaaaaa";
    let masked = masker.mask_text(secret).expect("mask");
    let midpoint = masked.len() / 2;
    let first = &masked[..midpoint];
    let second = &masked[midpoint..];
    let mut unmasker = StreamUnmasker::new(masker);
    let mut first_event = json!({"choices": [{"delta": {"content": first}}]});
    unmasker.unmask_json_event(&mut first_event);
    let first_text = first_event["choices"][0]["delta"]["content"]
        .as_str()
        .unwrap();
    assert!(
        secret.starts_with(first_text) || first_text.is_empty() || !first_text.contains(secret)
    );
    let mut second_event = json!({"choices": [{"delta": {"content": second}}]});
    unmasker.unmask_json_event(&mut second_event);
    let combined = format!(
        "{}{}",
        first_text,
        second_event["choices"][0]["delta"]["content"]
            .as_str()
            .unwrap()
    );
    assert_eq!(combined, secret);
}
