use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

pub struct InstanceLock {
    _file: File,
}

pub fn acquire_instance_lock(data_dir: &Path) -> Result<InstanceLock, String> {
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("unable to create data directory: {error}"))?;
    let path = data_dir.join("baton.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| format!("unable to open instance lock: {error}"))?;
    FileExt::try_lock_exclusive(&file).map_err(|_| {
        "another Baton instance is already running for this data directory".to_string()
    })?;
    Ok(InstanceLock { _file: file })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Macos,
    Linux,
}

pub struct AutostartSpec {
    pub executable: PathBuf,
    pub config: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartPlan {
    pub target: PathBuf,
    pub content: String,
}

fn current_platform() -> Platform {
    if cfg!(target_os = "windows") {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::Macos
    } else {
        Platform::Linux
    }
}

fn validate_argument(value: &Path, label: &str) -> Result<String, String> {
    if value.as_os_str().is_empty() {
        return Err(format!("{label} path is empty"));
    }
    let text = value.to_string_lossy().to_string();
    if text
        .chars()
        .any(|character| matches!(character, '"' | '\r' | '\n' | '\0'))
    {
        return Err(format!("{label} path contains unsupported characters"));
    }
    Ok(text)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn build_plan(
    platform: Platform,
    dir: &Path,
    spec: &AutostartSpec,
) -> Result<AutostartPlan, String> {
    let executable = validate_argument(&spec.executable, "executable")?;
    let config = match &spec.config {
        Some(path) => Some(validate_argument(path, "config")?),
        None => None,
    };
    let config_args = || match &config {
        Some(path) => format!(" --config \"{path}\""),
        None => String::new(),
    };
    match platform {
        Platform::Windows => Ok(AutostartPlan {
            target: dir.join("Baton.cmd"),
            content: format!(
                "@echo off\r\nstart \"\" \"{executable}\"{} \r\n",
                config_args()
            ),
        }),
        Platform::Linux => Ok(AutostartPlan {
            target: dir.join("baton.desktop"),
            content: format!(
                "[Desktop Entry]\nType=Application\nName=Baton\nComment=Baton AI Gateway\nExec=\"{executable}\"{} \nTerminal=false\n",
                config_args()
            ),
        }),
        Platform::Macos => {
            let mut arguments = format!("    <string>{}</string>\n", xml_escape(&executable));
            if let Some(path) = &config {
                arguments.push_str("    <string>--config</string>\n");
                arguments.push_str(&format!("    <string>{}</string>\n", xml_escape(path)));
            }
            Ok(AutostartPlan {
                target: dir.join("com.fongap.baton.plist"),
                content: format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>com.fongap.baton</string>\n  <key>ProgramArguments</key>\n  <array>\n{arguments}  </array>\n  <key>RunAtLoad</key>\n  <true/>\n</dict>\n</plist>\n"
                ),
            })
        }
    }
}

pub fn autostart_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("BATON_AUTOSTART_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    match current_platform() {
        Platform::Windows => std::env::var_os("APPDATA")
            .map(|base| {
                PathBuf::from(base)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("Startup")
            })
            .ok_or_else(|| "APPDATA is not set".to_string()),
        Platform::Macos => std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library").join("LaunchAgents"))
            .ok_or_else(|| "HOME is not set".to_string()),
        Platform::Linux => std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|base| base.join("autostart"))
            .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set".to_string()),
    }
}

pub fn plan_autostart(spec: &AutostartSpec) -> Result<AutostartPlan, String> {
    build_plan(current_platform(), &autostart_dir()?, spec)
}

pub fn write_plan(plan: &AutostartPlan) -> Result<(), String> {
    if let Some(parent) = plan.target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("unable to create autostart directory: {error}"))?;
    }
    fs::write(&plan.target, plan.content.as_bytes())
        .map_err(|error| format!("unable to write autostart entry: {error}"))
}

pub fn install_autostart(spec: &AutostartSpec) -> Result<PathBuf, String> {
    let plan = plan_autostart(spec)?;
    write_plan(&plan)?;
    Ok(plan.target)
}

pub fn uninstall_autostart() -> Result<Option<PathBuf>, String> {
    let target = build_plan(
        current_platform(),
        &autostart_dir()?,
        &AutostartSpec {
            executable: PathBuf::from("baton"),
            config: None,
        },
    )?
    .target;
    if !target.exists() {
        return Ok(None);
    }
    fs::remove_file(&target)
        .map_err(|error| format!("unable to remove autostart entry: {error}"))?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let base = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = base.join(format!("{prefix}-{}-{unique}", std::process::id()));
        fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn instance_lock_is_exclusive_and_releases() {
        let dir = temp_dir("baton-lock");
        let first = acquire_instance_lock(&dir).expect("first lock");
        assert!(acquire_instance_lock(&dir).is_err());
        drop(first);
        let second = acquire_instance_lock(&dir).expect("lock after release");
        drop(second);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autostart_plans_are_platform_specific_and_escaped() {
        let dir = PathBuf::from("autostart-test");
        let spec = AutostartSpec {
            executable: PathBuf::from(r"C:\Program Files\Baton\baton.exe"),
            config: Some(PathBuf::from(r"C:\Data\Baton\config.json")),
        };
        let windows = build_plan(Platform::Windows, &dir, &spec).expect("windows plan");
        assert_eq!(windows.target, dir.join("Baton.cmd"));
        assert!(windows.content.contains(
            r#"start "" "C:\Program Files\Baton\baton.exe" --config "C:\Data\Baton\config.json""#
        ));
        let linux = build_plan(Platform::Linux, &dir, &spec).expect("linux plan");
        assert_eq!(linux.target, dir.join("baton.desktop"));
        assert!(linux.content.contains("[Desktop Entry]"));
        assert!(
            linux
                .content
                .contains("--config \"C:\\Data\\Baton\\config.json\"")
        );
        let macos = build_plan(Platform::Macos, &dir, &spec).expect("macos plan");
        assert_eq!(macos.target, dir.join("com.fongap.baton.plist"));
        assert!(macos.content.contains("<string>--config</string>"));
        let invalid = AutostartSpec {
            executable: PathBuf::from("bad\npath"),
            config: None,
        };
        assert!(build_plan(Platform::Linux, &dir, &invalid).is_err());
    }

    #[test]
    fn autostart_write_and_remove_plan() {
        let dir = temp_dir("baton-autostart");
        let plan = build_plan(
            Platform::Linux,
            &dir,
            &AutostartSpec {
                executable: PathBuf::from("/opt/baton/baton"),
                config: None,
            },
        )
        .expect("plan");
        write_plan(&plan).expect("write plan");
        assert!(plan.target.exists());
        let content = fs::read_to_string(&plan.target).expect("read plan");
        assert!(content.contains("/opt/baton/baton"));
        fs::remove_file(&plan.target).expect("remove plan");
        assert!(!plan.target.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
