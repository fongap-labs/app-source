import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { uninstallDesktop } from "./desktop-install.mjs";

export function parseUninstallArgs(argv = []) {
  const options = { installDir: undefined, dataDir: undefined, purgeData: false };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    if (flag === "--purge-data") {
      options.purgeData = true;
    } else if (flag === "--install-dir" || flag === "--data-dir") {
      const value = argv[index + 1];
      if (!value) throw new RangeError(`Missing value for ${flag}.`);
      index += 1;
      if (flag === "--install-dir") options.installDir = resolve(value);
      else options.dataDir = resolve(value);
    } else {
      throw new RangeError(`Unknown uninstall argument: ${flag}.`);
    }
  }
  return options;
}

function main() {
  const options = parseUninstallArgs(process.argv.slice(2));
  const result = uninstallDesktop(options);
  if (result.removedBinary) process.stdout.write(`Removed ${result.binaryPath}\n`);
  if (result.removedManifest) process.stdout.write(`Removed ${result.manifestPath}\n`);
  if (result.purged) process.stdout.write(`Purged data directory: ${result.dataDir}\n`);
  else process.stdout.write(`Data retained: ${result.dataDir}${result.dataRetained ? "" : " (not present)"}\n`);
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
