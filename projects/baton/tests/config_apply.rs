mod common;

use common::{ADMIN_TOKEN, TempDir, base_config, start_site};
use serde_json::{Value, json};

fn client() -> reqwest::Client {
    common::client()
}

fn put_config(base: &str, body: &Value) -> reqwest::RequestBuilder {
    client()
        .put(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn config_put_hot_applies_and_rejects_conflicts_and_invalid_values() {
    let temp = TempDir::new("config-apply");
    let app = start_site(base_config(&temp), &temp).await;
    let base = &app.base;
    let mut config = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    config["routing"]["max_attempts"] = json!(5);

    let saved = put_config(base, &config)
        .send()
        .await
        .unwrap();
    assert_eq!(saved.status(), 200);
    let payload: Value = saved.json().await.unwrap();
    assert_eq!(payload["saved"], true);
    assert_eq!(payload["applied"], true);
    assert_eq!(payload["restartRequired"], false);
    assert_eq!(payload["revision"], 1);

    let state: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["routing"]["max_attempts"], 5);
    let status: Value = client()
        .get(format!("{base}/api/config/status"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["saved"], true);
    assert_eq!(status["applied"], true);
    assert_eq!(status["restartRequired"], false);

    let mut stale = config.clone();
    stale["baseRevision"] = json!(0);
    let conflict = put_config(base, &stale)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), 409);
    assert_eq!(conflict.json::<Value>().await.unwrap()["code"], "CONFIG_CONFLICT");

    let invalid = put_config(base, &json!({"schema_version": 1, "unknown": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), 422);
    let invalid_payload: Value = invalid.json().await.unwrap();
    assert_eq!(invalid_payload["code"], "INVALID_CONFIG");
    assert_eq!(invalid_payload["error"]["path"], "config");

    let validate = client()
        .post(format!("{base}/api/config/validate"))
        .bearer_auth(ADMIN_TOKEN)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(config.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(validate.status(), 200);
    assert_eq!(validate.json::<Value>().await.unwrap()["valid"], true);

    let state_after_invalid: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state_after_invalid["routing"]["max_attempts"], 5);
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn config_change_requiring_restart_preserves_runtime_and_can_restore_backup() {
    let temp = TempDir::new("config-restore");
    let app = start_site(base_config(&temp), &temp).await;
    let base = &app.base;
    let mut config = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    let initial_port = config["server"]["port"].clone();
    config["routing"]["max_attempts"] = json!(4);

    let first = put_config(base, &config)
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(first.json::<Value>().await.unwrap()["applied"], true);

    config["server"]["port"] = json!(19999);
    let restart = put_config(base, &config)
        .send()
        .await
        .unwrap();
    assert_eq!(restart.status(), 200);
    let payload: Value = restart.json().await.unwrap();
    assert_eq!(payload["saved"], true);
    assert_eq!(payload["applied"], false);
    assert_eq!(payload["restartRequired"], true);

    let status: Value = client()
        .get(format!("{base}/api/config/status"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["applied"], false);
    assert_eq!(status["restartRequired"], true);

    let running: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(running["listen"]["port"], app.state.listen_port as u64);
    assert_eq!(running["routing"]["max_attempts"], 4);

    let restored = client()
        .post(format!("{base}/api/config/restore"))
        .bearer_auth(ADMIN_TOKEN)
        .header("x-baton-csrf", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(restored.status(), 200);
    let restored_payload: Value = restored.json().await.unwrap();
    assert_eq!(restored_payload["restored"], true);
    assert_eq!(restored_payload["applied"], true);

    let saved_config: Value = client()
        .get(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(saved_config["config"]["server"]["port"], initial_port);
}
