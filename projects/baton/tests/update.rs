mod common;

use baton::update::{
    evaluate_rollback, fetch_artifact, fetch_manifest, parse_manifest, select_update,
    validate_artifact_urls, verify_manifest_signature,
};
use common::TempDir;
use serde_json::json;
use sha2::{Digest, Sha256};

fn sample_manifest(version: &str, artifact_path: &str, sha256: &str) -> serde_json::Value {
    json!({
        "schema_version": 1,
        "version": version,
        "artifacts": {
            "windows-x64": {"url": artifact_path, "sha256": sha256}
        }
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[test]
fn manifest_validation_and_version_selection_fail_closed() {
    let digest = "a".repeat(64);
    let manifest = parse_manifest(
        &sample_manifest("0.2.0", "C:\\Update Staging\\baton.zip", &digest).to_string(),
    )
    .expect("local artifact path with spaces accepted");
    assert!(manifest.artifacts.contains_key("windows-x64"));
    let manifest = parse_manifest(
        &json!({
            "schema_version": 1,
            "version": "0.2.0",
            "artifacts": {
                "windows-x64": {"url": "https://example.invalid/baton.zip", "sha256": "A".repeat(64)}
            }
        })
        .to_string(),
    )
    .expect("manifest");
    assert_eq!(manifest.artifacts["windows-x64"].sha256, digest);
    let plan = select_update(&manifest, "windows-x64", "0.1.0")
        .expect("selection")
        .expect("newer version");
    assert_eq!(plan.version, "0.2.0");
    assert!(
        select_update(&manifest, "windows-x64", "0.2.0")
            .expect("selection")
            .is_none()
    );
    assert!(select_update(&manifest, "linux-x64", "0.1.0").is_err());

    for invalid in [
        json!({"schema_version": 2, "version": "0.2.0", "artifacts": {}}).to_string(),
        json!({
            "schema_version": 1,
            "version": "0.1.0",
            "artifacts": {
                "windows-x64": {
                    "url": "https://example.invalid/baton release.zip",
                    "sha256": digest
                }
            }
        })
        .to_string(),
        json!({
            "schema_version": 1,
            "version": "0.2.0-beta",
            "artifacts": {"windows-x64": {"url": "https://example.invalid/baton.zip", "sha256": digest}}
        })
        .to_string(),
        json!({
            "schema_version": 1,
            "version": "0.2.0",
            "artifacts": {"windows-x64": {"url": "https://example.invalid/baton.zip", "sha256": "zz"}}
        })
        .to_string(),
        json!({
            "schema_version": 1,
            "version": "0.2.0",
            "artifacts": {"windows-x64": {"url": "https://example.invalid/baton.zip", "sha256": digest, "extra": 1}}
        })
        .to_string(),
    ] {
        assert!(parse_manifest(&invalid).is_err());
    }
}

#[tokio::test]
async fn updater_downloads_only_after_sha256_verification() {
    let temp = TempDir::new("update");
    let bytes = b"verified-release-artifact";
    let digest = sha256_hex(bytes);
    let artifact_path = temp.write_file("artifact.zip", "verified-release-artifact");
    let manifest_path = temp.write_file(
        "manifest.json",
        &sample_manifest("0.2.0", &artifact_path.to_string_lossy(), &digest).to_string(),
    );
    let manifest = fetch_manifest(&manifest_path.to_string_lossy())
        .await
        .expect("manifest");
    let plan = select_update(&manifest, "windows-x64", "0.1.0")
        .expect("selection")
        .expect("update");
    let destination = temp.path().join("staged.zip");
    let written = fetch_artifact(&plan.artifact.url, &plan.artifact.sha256, &destination)
        .await
        .expect("verified artifact");
    assert_eq!(written, bytes.len() as u64);
    assert_eq!(std::fs::read(&destination).expect("read staged"), bytes);
}

#[tokio::test]
async fn updater_signature_prefix_and_rollback_fail_closed() {
    let digest = "a".repeat(64);
    let manifest = parse_manifest(
        &json!({
            "schema_version": 1,
            "version": "0.2.0",
            "artifacts": {
                "windows-x64": {"url": "https://github.com/fongap-labs/app-source/releases/download/v0.2.0/Baton.zip", "sha256": digest}
            }
        })
        .to_string(),
    )
    .expect("manifest");
    validate_artifact_urls(
        &manifest,
        "https://github.com/fongap-labs/app-source/releases/download/",
    )
    .expect("allowed prefix");
    assert!(validate_artifact_urls(&manifest, "").is_err());
    assert!(validate_artifact_urls(&manifest, "https://example.invalid/").is_err());
    assert!(verify_manifest_signature("", b"{}", "").is_err());
    assert!(evaluate_rollback(None, "0.2.0").is_ok());
    assert_eq!(evaluate_rollback(None, "0.2.0").unwrap(), "0.2.0");
    assert_eq!(evaluate_rollback(Some("0.2.0"), "0.3.0").unwrap(), "0.3.0");
    assert_eq!(evaluate_rollback(Some("0.2.0"), "0.2.0").unwrap(), "0.2.0");
    assert!(evaluate_rollback(Some("0.2.0"), "0.1.9").is_err());
    let error = fetch_manifest("https://example.invalid/manifest.json")
        .await
        .expect_err("remote update must fail closed without built-in public key");
    assert!(error.contains("public signing key") || error.contains("signing public key"));
}

#[tokio::test]
async fn updater_rejects_checksum_mismatch_and_existing_output() {
    let temp = TempDir::new("update-reject");
    let artifact_path = temp.write_file("artifact.zip", "tampered");
    let wrong_digest = "0".repeat(64);
    let destination = temp.path().join("staged.zip");
    let error = fetch_artifact(
        &artifact_path.to_string_lossy(),
        &wrong_digest,
        &destination,
    )
    .await
    .expect_err("checksum mismatch");
    assert_eq!(error, "UPDATE_CHECKSUM_MISMATCH");
    assert!(!destination.exists());

    let bytes = b"release";
    let good_digest = sha256_hex(bytes);
    let good_path = temp.write_file("good.zip", "release");
    let existing = temp.write_file("existing.zip", "keep");
    let error = fetch_artifact(&good_path.to_string_lossy(), &good_digest, &existing)
        .await
        .expect_err("existing output must be rejected");
    assert!(error.contains("already exists"));
    assert_eq!(
        std::fs::read_to_string(&existing).expect("read existing"),
        "keep"
    );
    assert!(
        select_update(
            &parse_manifest(
                &sample_manifest("0.1.0", &good_path.to_string_lossy(), &good_digest).to_string()
            )
            .expect("manifest"),
            "windows-x64",
            "0.1.0"
        )
        .expect("selection")
        .is_none()
    );
}
