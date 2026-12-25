mod common;

use baton::config::APP_VERSION;
use baton::update::platform_key;
use baton::update_apply::{ApplyOutcome, apply_update, recover_install};
use common::TempDir;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

fn binary_name() -> &'static str {
    if cfg!(windows) { "baton.exe" } else { "baton" }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn create_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        writer.start_file(*name, options).expect("start zip file");
        writer.write_all(data).expect("write zip file");
    }
    writer.finish().expect("finish zip").into_inner()
}

fn create_tar_gz(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (name, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, *name, data.as_slice())
            .expect("append tar entry");
    }
    let encoder = builder.into_inner().expect("finish tar");
    encoder.finish().expect("finish gzip")
}

fn write_manifest(temp: &TempDir, version: &str, artifact: &Path, sha256: &str) -> String {
    let manifest = json!({
        "schema_version": 1,
        "version": version,
        "artifacts": {
            platform_key().expect("platform") : {
                "url": artifact.to_string_lossy(),
                "sha256": sha256
            }
        }
    });
    temp.write_file("manifest.json", &manifest.to_string())
        .to_string_lossy()
        .to_string()
}

fn setup_install(temp: &TempDir) -> (PathBuf, PathBuf, Value) {
    let install_dir = temp.path().join("install");
    let binary = install_dir.join("bin").join(binary_name());
    fs::create_dir_all(binary.parent().expect("parent")).expect("create bin dir");
    fs::write(&binary, b"old-binary-0.1.0").expect("write old binary");
    let manifest = json!({
        "schema_version": 1,
        "version": "0.1.0",
        "binary": format!("bin/{}", binary_name()),
        "data_dir": temp.path().join("data").to_string_lossy(),
        "autostart": false,
        "config": null
    });
    fs::write(
        install_dir.join(".baton-install.json"),
        serde_json::to_vec_pretty(&manifest).expect("manifest json"),
    )
    .expect("write install manifest");
    (install_dir, binary, manifest)
}

#[tokio::test]
async fn apply_replaces_binary_and_updates_install_manifest() {
    let temp = TempDir::new("update-apply");
    let (install_dir, binary, _) = setup_install(&temp);
    let new_binary = b"new-binary-0.2.0";
    let archive = create_zip(&[
        ("Baton-desktop/bin/README.txt", b"ignored"),
        (
            &format!("Baton-desktop/bin/{}", binary_name()),
            new_binary.as_slice(),
        ),
        ("Baton-desktop/VERSION", b"0.2.0\n"),
    ]);
    let artifact = temp.write_file("Baton-desktop.zip", "");
    fs::write(&artifact, &archive).expect("write archive");
    let manifest = write_manifest(&temp, "0.2.0", &artifact, &sha256_hex(&archive));
    let outcome = apply_update(&manifest, Some(&install_dir), true)
        .await
        .expect("apply update");
    assert_eq!(
        outcome,
        ApplyOutcome::Replaced {
            current: APP_VERSION.to_string(),
            version: "0.2.0".to_string(),
            binary_path: binary.clone(),
        }
    );
    assert_eq!(fs::read(&binary).expect("read new binary"), new_binary);
    let install_manifest: Value = serde_json::from_str(
        &fs::read_to_string(install_dir.join(".baton-install.json")).expect("read manifest"),
    )
    .expect("parse manifest");
    assert_eq!(install_manifest["version"], "0.2.0");
    assert_eq!(install_manifest["binary"], format!("bin/{}", binary_name()));
    let state: Value = serde_json::from_str(
        &fs::read_to_string(install_dir.join("update-state.json")).expect("read update state"),
    )
    .expect("parse update state");
    assert_eq!(state["highest_version"], "0.2.0");
    let leftovers: Vec<String> = fs::read_dir(&install_dir)
        .expect("read install dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| {
            name.starts_with(".baton-update")
                || name.starts_with(".baton-journal")
                || name.starts_with(".baton-install.json.")
                || name.contains(".part")
        })
        .collect();
    assert!(leftovers.is_empty(), "unexpected leftovers: {leftovers:?}");
}

#[tokio::test]
async fn apply_fails_closed_on_checksum_version_and_rollback() {
    let temp = TempDir::new("update-apply-reject");
    let (install_dir, binary, _) = setup_install(&temp);
    let archive = create_zip(&[
        (
            &format!("Baton-desktop/bin/{}", binary_name()),
            b"new-binary-0.2.0".as_slice(),
        ),
        ("Baton-desktop/VERSION", b"0.2.0\n"),
    ]);
    let artifact = temp.write_file("archive.zip", "");
    fs::write(&artifact, &archive).expect("write archive");

    let bad_sha = write_manifest(&temp, "0.2.0", &artifact, &"0".repeat(64));
    let error = apply_update(&bad_sha, Some(&install_dir), true)
        .await
        .expect_err("checksum must fail");
    assert_eq!(error, "UPDATE_CHECKSUM_MISMATCH");
    assert_eq!(fs::read(&binary).expect("old binary"), b"old-binary-0.1.0");

    let mismatch_archive = create_zip(&[
        (
            &format!("Baton-desktop/bin/{}", binary_name()),
            b"new-binary-0.3.0".as_slice(),
        ),
        ("Baton-desktop/VERSION", b"0.3.0\n"),
    ]);
    let mismatch_artifact = temp.write_file("mismatch.zip", "");
    fs::write(&mismatch_artifact, &mismatch_archive).expect("write mismatch archive");
    let mismatch_manifest = write_manifest(
        &temp,
        "0.2.0",
        &mismatch_artifact,
        &sha256_hex(&mismatch_archive),
    );
    let error = apply_update(&mismatch_manifest, Some(&install_dir), true)
        .await
        .expect_err("version mismatch must fail");
    assert!(error.contains("version does not match"));
    assert_eq!(fs::read(&binary).expect("old binary"), b"old-binary-0.1.0");

    fs::write(
        install_dir.join("update-state.json"),
        r#"{"highest_version":"0.9.0"}"#,
    )
    .expect("write seen version");
    let rollback_manifest = write_manifest(&temp, "0.2.0", &artifact, &sha256_hex(&archive));
    let error = apply_update(&rollback_manifest, Some(&install_dir), true)
        .await
        .expect_err("rollback must fail");
    assert!(error.contains("rollback"));
    assert_eq!(fs::read(&binary).expect("old binary"), b"old-binary-0.1.0");
}

#[tokio::test]
async fn apply_supports_tar_gz_archives_without_install_manifest() {
    let temp = TempDir::new("update-apply-tar");
    let install_dir = temp.path().join("fresh-install");
    let new_binary = b"new-binary-tar-0.2.0";
    let archive = create_tar_gz(&[
        (
            &format!("Baton-desktop/bin/{}", binary_name()),
            new_binary.to_vec(),
        ),
        ("Baton-desktop/VERSION", b"0.2.0\n".to_vec()),
    ]);
    let artifact = temp.write_file("archive.tar.gz", "");
    fs::write(&artifact, &archive).expect("write tar archive");
    let manifest = write_manifest(&temp, "0.2.0", &artifact, &sha256_hex(&archive));
    let outcome = apply_update(&manifest, Some(&install_dir), true)
        .await
        .expect("apply tar.gz");
    assert!(matches!(outcome, ApplyOutcome::Replaced { .. }));
    let installed = install_dir.join("bin").join(binary_name());
    assert_eq!(fs::read(&installed).expect("read installed"), new_binary);
    assert!(!install_dir.join(".baton-update-journal.json").exists());
}

#[test]
fn recovery_promotes_new_or_restores_backup_after_interrupted_swap() {
    let temp = TempDir::new("update-recover");
    let install_dir = temp.path().join("install");
    let bin_dir = install_dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin");
    let target = bin_dir.join(binary_name());
    let new_path = bin_dir.join(".new-binary");
    let backup = bin_dir.join(".old-binary");
    fs::write(&new_path, b"new-binary").expect("write new");
    fs::write(&backup, b"old-binary").expect("write backup");
    let journal = json!({
        "state": "swapping",
        "version": "0.2.0",
        "target": format!("bin/{}", binary_name()),
        "new_binary": "bin/.new-binary",
        "backup": "bin/.old-binary"
    });
    fs::write(
        install_dir.join(".baton-update-journal.json"),
        journal.to_string(),
    )
    .expect("write journal");
    recover_install(&install_dir).expect("recover new binary");
    assert_eq!(fs::read(&target).expect("target"), b"new-binary");
    assert!(!backup.exists());
    assert!(!new_path.exists());
    assert!(!install_dir.join(".baton-update-journal.json").exists());

    fs::remove_file(&target).expect("remove target");
    fs::write(&backup, b"old-binary").expect("write backup again");
    let journal = json!({
        "state": "swapping",
        "version": "0.2.0",
        "target": format!("bin/{}", binary_name()),
        "new_binary": "bin/.missing-new",
        "backup": "bin/.old-binary"
    });
    fs::write(
        install_dir.join(".baton-update-journal.json"),
        journal.to_string(),
    )
    .expect("write journal");
    recover_install(&install_dir).expect("restore backup");
    assert_eq!(fs::read(&target).expect("restored target"), b"old-binary");
    assert!(!backup.exists());
    assert!(!install_dir.join(".baton-update-journal.json").exists());
}
