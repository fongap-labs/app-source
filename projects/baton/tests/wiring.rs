mod common;

use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_site};
use serde_json::{Value, json};

fn admin_post(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(body.to_string())
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn agent_wiring_generates_verifies_applies_and_restores_without_overwriting_user_edits() {
    let temp = TempDir::new("wiring");
    let home = temp.path().join("home");
    std::fs::create_dir_all(home.join(".delta")).unwrap();
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    let original = json!({"plugins": ["keep-me"], "custom": 42});
    let delta_config = home.join(".delta/config.json");
    std::fs::write(&delta_config, original.to_string()).unwrap();
    let codex_config = home.join(".codex/config.toml");
    std::fs::write(&codex_config, "custom_setting = true\n").unwrap();
    unsafe {
        std::env::set_var("BATON_WIRING_HOME", &home);
        std::env::remove_var("BATON_DELIVERY");
        std::env::remove_var("BATON_EXTERNAL_URL");
    }

    let mut config = base_config(&temp);
    config.default_model = Some("my-model".to_string());
    config.models.push(baton::config::ModelConfig {
        id: "my-model".to_string(),
        aliases: vec!["fast".to_string()],
        display_name: None,
        capabilities: Vec::new(),
        enabled: true,
    });
    let app = start_site(config, &temp).await;
    let base = &app.base;

    let detect: Value = client()
        .get(format!("{base}/api/wiring/detect"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(detect["delivery"], "desktop");
    assert_eq!(detect["defaultModel"], "my-model");
    assert_eq!(detect["gatewayKeyConfigured"], true);
    let detected_delta = detect["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "delta")
        .unwrap();
    assert_eq!(detected_delta["detected"], true);

    for client_id in ["delta", "dsh", "opencode", "codex", "claude-code", "gemini-cli"] {
        let generated: Value = admin_post(base, "/api/wiring/config", json!({"client": client_id}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let env = generated["env"].as_object().unwrap();
        let combined = env.values().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
        assert!(combined.contains(&app.state.gateway_url), "missing gateway url for {client_id}");
        assert!(combined.contains(GATEWAY_KEY), "missing real gateway key for {client_id}");
        assert!(combined.contains("my-model"), "missing default model for {client_id}");
        assert!(!combined.contains("baton-local"), "hardcoded key for {client_id}");
    }

    let verified: Value = admin_post(base, "/api/wiring/verify", json!({"client": "delta"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(verified["verified"], true);

    let applied: Value = admin_post(base, "/api/wiring/apply", json!({"client": "delta"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied["applied"], true);
    let after: Value = serde_json::from_str(&std::fs::read_to_string(&delta_config).unwrap()).unwrap();
    assert_eq!(after["plugins"][0], "keep-me");
    assert_eq!(after["custom"], 42);
    assert_eq!(after["env"]["OPENAI_API_KEY"], GATEWAY_KEY);
    assert_eq!(after["env"]["OPENAI_MODEL"], "my-model");
    let backup = applied["backupPath"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&std::fs::read_to_string(backup).unwrap()).unwrap(),
        original
    );

    let applied_text = applied["preview"].as_str().unwrap().to_string();
    std::fs::write(&delta_config, format!("{applied_text}\n// external edit")).unwrap();
    let conflict = admin_post(base, "/api/wiring/restore", json!({"client": "delta"}))
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), 409);
    assert_eq!(conflict.json::<Value>().await.unwrap()["code"], "CONFIG_MODIFIED_EXTERNALLY");

    std::fs::write(&delta_config, &applied_text).unwrap();
    let restored: Value = admin_post(base, "/api/wiring/restore", json!({"client": "delta"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(restored["restored"], true, "restore failed: {restored}");
    assert_eq!(
        serde_json::from_str::<Value>(&std::fs::read_to_string(&delta_config).unwrap()).unwrap(),
        original
    );

    let codex_apply = admin_post(base, "/api/wiring/apply", json!({"client": "codex"}))
        .send()
        .await
        .unwrap();
    assert_eq!(codex_apply.status(), 200);
    let codex_after = std::fs::read_to_string(&codex_config).unwrap();
    assert!(codex_after.contains("custom_setting = true"));
    assert!(codex_after.contains("[model_providers.baton]"));
    assert!(codex_after.contains("model = \"my-model\""));

    unsafe { std::env::set_var("BATON_DELIVERY", "docker") };
    let docker_apply = admin_post(base, "/api/wiring/apply", json!({"client": "delta"}))
        .send()
        .await
        .unwrap();
    assert_eq!(docker_apply.status(), 409);
    assert_eq!(docker_apply.json::<Value>().await.unwrap()["code"], "HOST_CONFIG_UNAVAILABLE");
    unsafe { std::env::remove_var("BATON_DELIVERY") };
}
