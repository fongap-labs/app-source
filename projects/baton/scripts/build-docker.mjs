import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ASSET_NAME = "Baton-linux-x64.oci";
const TARGET = "x86_64-unknown-linux-gnu";
const VERSION_PATTERN = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

export function parseDockerBuildArgs(argv = []) {
  const values = {};
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index];
    const value = argv[index + 1];
    if (flag === "--target" || flag === "--version" || flag === "--output-dir") {
      if (value === undefined || value === "") {
        throw new RangeError(`Missing value for ${flag}.`);
      }
      values[flag] = value;
    } else {
      throw new RangeError(`Unknown docker build argument: ${String(flag)}.`);
    }
  }
  if (!values["--target"] || !values["--version"] || !values["--output-dir"]) {
    throw new RangeError("Usage: build-docker.mjs --target <target> --version <version> --output-dir <dir>");
  }
  if (values["--target"] !== TARGET) {
    throw new RangeError(`Unsupported docker build target: ${values["--target"]}.`);
  }
  if (!VERSION_PATTERN.test(values["--version"])) {
    throw new RangeError(`Invalid release version: ${values["--version"]}.`);
  }
  return Object.freeze({
    target: values["--target"],
    version: values["--version"],
    outputDir: resolve(values["--output-dir"]),
  });
}

export function buildDocker({ target, version, outputDir, spawn = spawnSync }) {
  if (target !== TARGET) {
    throw new RangeError(`Unsupported docker build target: ${target}.`);
  }
  if (!VERSION_PATTERN.test(version)) {
    throw new RangeError(`Invalid release version: ${version}.`);
  }
  const dockerfile = join(productRoot, "Dockerfile");
  if (!existsSync(dockerfile)) {
    throw new Error("Dockerfile is missing from the product root.");
  }
  mkdirSync(outputDir, { recursive: true });
  const stagingDir = join(outputDir, ".packaging");
  rmSync(stagingDir, { recursive: true, force: true });
  mkdirSync(stagingDir, { recursive: true });
  const assetPath = join(stagingDir, ASSET_NAME);
  const builder = `baton-release-${process.pid}`;
  const create = spawn(
    "docker",
    ["buildx", "create", "--name", builder, "--driver", "docker-container"],
    { encoding: "utf8", stdio: "pipe" }
  );
  if (create.error || create.status !== 0) {
    const detail = create.error?.message ?? ((create.stderr || "").trim() || `exit code ${create.status}`);
    throw new Error(`Docker Buildx builder creation failed: ${detail}`);
  }
  let buildError;
  try {
    const result = spawn(
      "docker",
      [
        "buildx",
        "build",
        "--builder",
        builder,
        "--platform",
        "linux/amd64",
        "--provenance=false",
        "--sbom=false",
        "--build-arg",
        `BATON_VERSION=${version}`,
        "--output",
        `type=oci,dest=${assetPath}`,
        "--file",
        dockerfile,
        productRoot,
      ],
      { encoding: "utf8", stdio: "pipe" }
    );
    if (result.error || result.status !== 0) {
      const detail = result.error?.message ?? ((result.stderr || "").trim() || `exit code ${result.status}`);
      throw new Error(`Docker buildx failed: ${detail}`);
    }
    if (!existsSync(assetPath) || statSync(assetPath).size === 0) {
      throw new Error("Docker build did not produce a non-empty OCI archive.");
    }
    writeFileSync(
      join(stagingDir, "recipe.json"),
      JSON.stringify({ input: ASSET_NAME, output: ASSET_NAME })
    );
    return Object.freeze({ asset: ASSET_NAME, path: assetPath, bytes: statSync(assetPath).size });
  } catch (error) {
    buildError = error;
    throw error;
  } finally {
    let cleanup;
    try {
      cleanup = spawn("docker", ["buildx", "rm", "--force", builder], {
        encoding: "utf8",
        stdio: "pipe",
      });
    } catch (error) {
      if (!buildError) {
        throw new Error(`Docker Buildx builder cleanup failed: ${error.message}`);
      }
    }
    if (cleanup && (cleanup.error || cleanup.status !== 0) && !buildError) {
      const detail = cleanup.error?.message ?? ((cleanup.stderr || "").trim() || `exit code ${cleanup.status}`);
      throw new Error(`Docker Buildx builder cleanup failed: ${detail}`);
    }
  }
}

async function main() {
  const options = parseDockerBuildArgs(process.argv.slice(2));
  const result = buildDocker(options);
  process.stdout.write(`Built ${result.asset} (${result.bytes} bytes)\n`);
}

const isMain =
  process.argv[1] !== undefined &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url;

if (isMain) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(65);
  });
}
