import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { installDesktop } from "./desktop-install.mjs";

export function parseInstallArgs(argv = []) {
  const options = { sourceDir: undefined, installDir: undefined, dataDir: undefined, configPath: undefined, autostart: false };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    if (flag === "--autostart") {
      options.autostart = true;
    } else if (["--source", "--install-dir", "--data-dir", "--config"].includes(flag)) {
      const value = argv[index + 1];
      if (!value) throw new RangeError(`Missing value for ${flag}.`);
      index += 1;
      if (flag === "--source") options.sourceDir = resolve(value);
      else if (flag === "--install-dir") options.installDir = resolve(value);
      else if (flag === "--data-dir") options.dataDir = resolve(value);
      else options.configPath = resolve(value);
    } else {
      throw new RangeError(`Unknown install argument: ${flag}.`);
    }
  }
  if (!options.sourceDir) throw new RangeError("Usage: install-desktop.mjs --source <extracted-desktop-dir> [--install-dir <dir>] [--data-dir <dir>] [--config <path>] [--autostart]");
  return options;
}

function main() {
  const options = parseInstallArgs(process.argv.slice(2));
  const result = installDesktop(options);
  process.stdout.write(`Installed Baton ${result.version} to ${result.binaryPath}\n`);
  process.stdout.write(`Data directory: ${result.dataDir}\n`);
  if (result.manifest.autostart) process.stdout.write("Login autostart enabled.\n");
}

const isMain =
  process.argv[1] !== undefined &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  try {
    main();
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exit(64);
  }
}
