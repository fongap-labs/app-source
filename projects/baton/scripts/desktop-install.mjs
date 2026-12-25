import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { posix, win32 } from "node:path";

function pathApi(platform) {
  return platform === "win32" ? win32 : posix;
}

export const MANIFEST_NAME = ".baton-install.json";
export const SCHEMA_VERSION = 1;

export function desktopBinaryName(platform = process.platform) {
  return platform === "win32" ? "baton.exe" : "baton";
}

export function resolveDesktopPaths({
  platform = process.platform,
  env = process.env,
  installDir,
  dataDir,
} = {}) {
  const path = pathApi(platform);
  const join = path.join;
  const resolve = path.resolve;
  const home = env.HOME || env.USERPROFILE || env.APPDATA || "";
  let defaultInstall;
  if (platform === "win32") {
    defaultInstall = join(env.LOCALAPPDATA || join(home, "AppData", "Local"), "Programs", "Baton");
  } else if (platform === "darwin") {
    defaultInstall = join(home, "Library", "Application Support", "Baton");
  } else {
    defaultInstall = join(env.XDG_DATA_HOME || join(home, ".local", "share"), "Baton");
  }
  let defaultData;
  if (env.BATON_DATA_DIR) {
    defaultData = env.BATON_DATA_DIR;
  } else if (platform === "win32") {
    defaultData = join(env.APPDATA || join(home, "AppData", "Roaming"), "Baton");
  } else {
    defaultData = join(env.XDG_DATA_HOME || home, "Baton");
  }
  const resolvedInstallDir = resolve(installDir || defaultInstall);
  return {
    installDir: resolvedInstallDir,
    binaryPath: join(resolvedInstallDir, "bin", desktopBinaryName(platform)),
    manifestPath: join(resolvedInstallDir, MANIFEST_NAME),
    dataDir: resolve(dataDir || defaultData),
  }; 
}

function runBinary(run, binaryPath, args, env) {
  const result = run(binaryPath, args, { encoding: "utf8", env });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`Baton command failed (${args.join(" ")}): ${(result.stderr || "").trim()}`);
  }
}

export function installDesktop({
  platform = process.platform,
  env = process.env,
  sourceDir,
  installDir,
  dataDir,
  configPath,
  autostart = false,
  run = spawnSync,
}) {
  if (!sourceDir) throw new RangeError("Missing --source <extracted-desktop-directory>.");
  const path = pathApi(platform);
  const { dirname, join, relative, resolve } = path;
  const sourceRoot = resolve(sourceDir);
  const binaryName = desktopBinaryName(platform);
  const sourceBinary = join(sourceRoot, "bin", binaryName);
  if (!existsSync(sourceBinary)) throw new Error(`Source binary not found: ${sourceBinary}`);
  const paths = resolveDesktopPaths({ platform, env, installDir, dataDir });
  const versionPath = join(sourceRoot, "VERSION");
  const version = existsSync(versionPath) ? readFileSync(versionPath, "utf8").trim() : "unknown";
  const resolvedConfig = configPath ? resolve(configPath) : null;
  mkdirSync(dirname(paths.binaryPath), { recursive: true });
  writeFileSync(paths.binaryPath, readFileSync(sourceBinary));
  if (platform !== "win32") chmodSync(paths.binaryPath, 0o755);
  if (autostart) {
    const args = ["--install-autostart"];
    if (resolvedConfig) args.push("--config", resolvedConfig);
    runBinary(run, paths.binaryPath, args, env);
  }
  const manifest = {
    schema_version: SCHEMA_VERSION,
    version,
    binary: relative(paths.installDir, paths.binaryPath),
    data_dir: paths.dataDir,
    autostart: Boolean(autostart),
    config: resolvedConfig,
  };
  writeFileSync(paths.manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  return { ...paths, version, manifest };
}

function safePurgeTarget(target, paths, platform, env) {
  const path = pathApi(platform);
  const absolute = path.resolve(target);
  const home = env.HOME || env.USERPROFILE || env.APPDATA || "";
  const forbidden = [path.parse(absolute).root, path.resolve(home || "."), paths.installDir];
  if (!path.isAbsolute(target) && !absolute) throw new Error("Data directory is not absolute.");
  if (forbidden.some((entry) => path.resolve(entry) === absolute)) {
    throw new Error(`Refusing to purge unsafe data directory: ${absolute}`);
  }
  const relativeToInstall = path.relative(paths.installDir, absolute);
  const installInsideData =
    relativeToInstall === "" ||
    (!relativeToInstall.startsWith("..") && !path.isAbsolute(relativeToInstall));
  const dataInsideInstall = path.relative(absolute, paths.installDir);
  const installNested =
    !dataInsideInstall.startsWith("..") && !path.isAbsolute(dataInsideInstall);
  if (installInsideData || installNested) {
    throw new Error(`Refusing to purge data directory overlapping install directory: ${absolute}`);
  }
  return absolute;
}

export function uninstallDesktop({
  platform = process.platform,
  env = process.env,
  installDir,
  dataDir,
  purgeData = false,
  run = spawnSync,
}) {
  const path = pathApi(platform);
  const { isAbsolute, relative, resolve } = path;
  const paths = resolveDesktopPaths({ platform, env, installDir, dataDir });
  let manifest = null;
  if (existsSync(paths.manifestPath)) {
    manifest = JSON.parse(readFileSync(paths.manifestPath, "utf8"));
    if (manifest.schema_version !== SCHEMA_VERSION) {
      throw new Error("Unsupported desktop install manifest version.");
    }
    if (typeof manifest.binary !== "string" || manifest.binary.length === 0) {
      throw new Error("Desktop install manifest is missing the binary path.");
    }
    const resolvedBinary = resolve(paths.installDir, manifest.binary);
    const relativeBinary = relative(paths.installDir, resolvedBinary);
    if (relativeBinary.startsWith("..") || isAbsolute(relativeBinary)) {
      throw new Error("Desktop install manifest binary escapes the install directory.");
    }
    if (manifest.autostart && existsSync(resolvedBinary)) {
      runBinary(run, resolvedBinary, ["--uninstall-autostart"], env);
    }
  }
  const binaryPath = manifest ? resolve(paths.installDir, manifest.binary) : paths.binaryPath;
  const removedBinary = existsSync(binaryPath);
  if (removedBinary) rmSync(binaryPath, { force: true });
  const removedManifest = existsSync(paths.manifestPath);
  if (removedManifest) rmSync(paths.manifestPath, { force: true });
  const targetData = resolve(dataDir || manifest?.data_dir || paths.dataDir);
  let purged = false;
  if (purgeData && existsSync(targetData)) {
    const safe = safePurgeTarget(targetData, { ...paths, dataDir: targetData }, platform, env);
    rmSync(safe, { recursive: true, force: true });
    purged = true;
  }
  return {
    installDir: paths.installDir,
    binaryPath,
    manifestPath: paths.manifestPath,
    removedBinary,
    removedManifest,
    dataDir: targetData,
    purged,
    dataRetained: !purged && existsSync(targetData),
  };
}
