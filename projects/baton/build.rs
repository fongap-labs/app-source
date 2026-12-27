use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/baton.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/baton.ico");
        resource
            .compile()
            .expect("unable to embed Baton Windows application icon");
    }

    println!("cargo:rerun-if-env-changed=BATON_VERSION");
    let version = env::var("BATON_VERSION")
        .unwrap_or_else(|_| env::var("CARGO_PKG_VERSION").expect("package version"));
    println!("cargo:rustc-env=BATON_VERSION={version}");
    println!("cargo:rerun-if-changed=web/design/tokens.json");
    println!("cargo:rerun-if-changed=web/src");
    println!("cargo:rerun-if-changed=web/scripts/build.mjs");
    println!("cargo:rerun-if-changed=web/tsconfig.json");
    println!("cargo:rerun-if-changed=web/package.json");
    println!("cargo:rerun-if-changed=web/dist");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let web_dir = manifest_dir.join("web");
    let dist_dir = web_dir.join("dist");
    let entry = dist_dir.join("app.js");

    if env::var("BATON_SKIP_WEB_BUILD").ok().as_deref() != Some("1")
        && needs_web_build(&web_dir, &dist_dir)
    {
        let node = env::var("NODE").unwrap_or_else(|_| "node".to_string());
        let script = web_dir.join("scripts").join("build.mjs");
        let status = std::process::Command::new(&node)
            .arg(&script)
            .current_dir(&manifest_dir)
            .status()
            .unwrap_or_else(|error| panic!("failed to launch web build with {node}: {error}"));
        if !status.success() {
            panic!("web build failed with status {status}");
        }
    }

    if !entry.exists() {
        panic!("missing web/dist/app.js; run npm ci && npm run build in web/");
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("out dir"));
    let assets_path = out_dir.join("assets.rs");
    let mut assets = Vec::new();
    collect_assets(&dist_dir, &dist_dir, &mut assets);
    assets.sort_by(|left, right| left.0.cmp(&right.0));

    let mut source = String::from("pub static ASSETS: &[(&str, &[u8], &str)] = &[\n");
    for (name, path, content_type) in assets {
        let absolute = path.to_string_lossy().replace('\\', "/");
        source.push_str(&format!(
            "    (\"/{name}\", include_bytes!(\"{absolute}\"), \"{content_type}\"),\n"
        ));
    }
    source.push_str("];\n");
    fs::write(&assets_path, source).expect("write generated assets");
}

fn latest_mtime(path: &Path) -> u64 {
    let Ok(metadata) = fs::metadata(path) else {
        return 0;
    };
    if metadata.is_file() {
        return metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
    }
    let mut latest = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            if child.file_name().and_then(|name| name.to_str()) == Some("node_modules") {
                continue;
            }
            latest = latest.max(latest_mtime(&child));
        }
    }
    latest
}

fn needs_web_build(web_dir: &Path, dist_dir: &Path) -> bool {
    let entry = dist_dir.join("app.js");
    if !entry.exists() {
        return true;
    }
    let dist_mtime = latest_mtime(dist_dir);
    for source in ["src", "design", "scripts", "tsconfig.json", "package.json"] {
        let path = web_dir.join(source);
        if latest_mtime(&path) > dist_mtime {
            return true;
        }
    }
    false
}

fn collect_assets(
    root: &Path,
    directory: &Path,
    assets: &mut Vec<(String, PathBuf, &'static str)>,
) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_assets(root, &path, assets);
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let name = relative.to_string_lossy().replace('\\', "/");
        let content_type = match path.extension().and_then(|value| value.to_str()) {
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("json") => "application/json; charset=utf-8",
            Some("woff2") => "font/woff2",
            Some("html") => "text/html; charset=utf-8",
            _ => "application/octet-stream",
        };
        assets.push((name, path, content_type));
    }
}
