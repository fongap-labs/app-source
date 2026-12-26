import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { createTarGz, createZip } from "../../scripts/archive.mjs";
import { readTarEntries, readZipEntries } from "../../scripts/accept-desktop.mjs";
import { parseDockerBuildArgs, buildDocker } from "../../scripts/build-docker.mjs";
import { parseDesktopBuildArgs } from "../../scripts/build-desktop.mjs";

const webRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const productRoot = resolve(webRoot, "..");
const repoRoot = resolve(productRoot, "..", "..");

function withTemp(run) {
  const directory = mkdtempSync(join(webRoot, ".tmp-tooling-"));
  try {
    return run(directory);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test("archive writers produce deterministic readable archives", () => {
  const entries = [
    { name: "Baton-desktop-linux-x64/VERSION", data: "0.1.0\n", mode: 0o644 },
    { name: "Baton-desktop-linux-x64/bin/baton", data: Buffer.from("binary"), mode: 0o755 },
  ];
  const tar = createTarGz(entries);
  assert.deepEqual(tar, createTarGz([...entries].reverse()));
  const parsedTar = readTarEntries(tar, "Baton-desktop-linux-x64");
  assert.equal(parsedTar.get("Baton-desktop-linux-x64/VERSION").data.toString("utf8"), "0.1.0\n");
  assert.notEqual(parsedTar.get("Baton-desktop-linux-x64/bin/baton").mode & 0o111, 0);

  const zip = createZip(entries);
  assert.deepEqual(zip, createZip([...entries].reverse()));
  const parsedZip = readZipEntries(zip, "Baton-desktop-linux-x64");
  assert.equal(parsedZip.get("Baton-desktop-linux-x64/bin/baton").data.toString("utf8"), "binary");
  assert.throws(() => createZip([{ name: "../escape", data: "x" }]), /invalid/);
});

test("desktop and docker build argument parsers fail closed", () => {
  assert.throws(() => parseDesktopBuildArgs([]), /Usage: build-desktop/);
  assert.throws(
    () => parseDesktopBuildArgs(["--target", "bogus", "--version", "0.1.0", "--output-dir", "out"]),
    /Unsupported desktop build target/,
  );
  assert.throws(
    () => parseDesktopBuildArgs(["--target", "x86_64-pc-windows-msvc", "--version", "v0.1.0", "--output-dir", "out"]),
    /Invalid release version/,
  );
  const parsed = parseDockerBuildArgs([
    "--target",
    "aarch64-unknown-linux-gnu",
    "--version",
    "0.1.0",
    "--output-dir",
    "out",
  ]);
  assert.equal(parsed.target, "aarch64-unknown-linux-gnu");
  assert.throws(
    () => parseDockerBuildArgs(["--target", "bogus", "--version", "0.1.0", "--output-dir", "out"]),
    /Unsupported docker build target/,
  );
});

test("docker build driver invokes buildx with OCI output and cleans up", () => {
  withTemp((outputDir) => {
    const calls = [];
    const result = buildDocker({
      target: "aarch64-unknown-linux-gnu",
      version: "0.1.0",
      outputDir,
      spawn: (command, args) => {
        calls.push({ command, args });
        if (args[1] === "build") {
          const output = args.find((argument) => argument.startsWith("type=oci,dest="));
          writeFileSync(output.slice("type=oci,dest=".length), "oci-archive");
        }
        return { status: 0, stdout: "", stderr: "" };
      },
    });
    assert.equal(result.asset, "Baton-linux-arm64.oci");
    assert.equal(calls.length, 3);
    assert.ok(calls[1].args.includes("linux/arm64"));
    assert.ok(calls[1].args.includes("BATON_VERSION=0.1.0"));
    assert.equal(calls[1].args.at(-1), repoRoot);
    assert.deepEqual(calls[2].args, ["buildx", "rm", "--force", calls[0].args[3]]);
    assert.deepEqual(
      JSON.parse(readFileSync(join(outputDir, ".packaging", "recipe.json"), "utf8")),
      { input: "Baton-linux-arm64.oci", output: "Baton-linux-arm64.oci" },
    );
    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "0.1.0",
          outputDir,
          spawn: () => ({ error: new Error("spawn docker ENOENT"), status: null }),
        }),
      /Docker Buildx builder creation failed/,
    );
    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "0.1.0",
          outputDir,
          spawn: (_command, args) => {
            if (args[1] === "create") return { status: 0, stdout: "", stderr: "" };
            if (args[1] === "build") return { status: 1, stdout: "", stderr: "buildx unavailable" };
            return { status: 0, stdout: "", stderr: "" };
          },
        }),
      /Docker buildx failed: buildx unavailable/,
    );
  });
});

test("release manifest declares desktop platforms and both docker architectures", () => {
  const manifest = JSON.parse(readFileSync(join(productRoot, "release.manifest.json"), "utf8"));
  assert.equal(manifest.schema_version, 1);
  assert.equal(manifest.root, "projects/baton");
  assert.equal(manifest.license_expression, "MIT");
  assert.equal(manifest.target_repository, "fongap-labs/app-source");
  assert.equal(readFileSync(join(productRoot, manifest.node_version_file), "utf8").trim(), "24.24.0");
  const ids = manifest.builds.map((build) => build.id);
  assert.deepEqual(ids, [
    "desktop-linux-x64",
    "desktop-windows-x64",
    "desktop-macos-arm64",
    "docker-linux-x64",
    "docker-linux-arm64",
  ]);
  for (const build of manifest.builds) {
    assert.equal(existsSync(join(productRoot, build.script)), true, build.script);
    if (build.acceptance_script) {
      assert.equal(existsSync(join(productRoot, build.acceptance_script)), true, build.acceptance_script);
    }
    assert.ok(build.assets.includes(build.attest_asset));
    if (build.packaging) {
      assert.equal(build.setup_rust, false);
      assert.equal(build.packaging.type, "container");
      assert.equal(build.packaging.format, "oci");
    } else {
      assert.equal(build.setup_rust, true);
    }
  }
  assert.deepEqual(
    manifest.builds.filter((build) => build.packaging).map((build) => build.packaging.arch),
    ["x64", "arm64"],
  );
});

test("Dockerfile is multi-stage, non-root, and excludes Node from the production image", () => {
  const dockerfile = readFileSync(join(productRoot, "Dockerfile"), "utf8");
  const stages = dockerfile.split(/^FROM /m).filter(Boolean);
  assert.ok(stages.length >= 3);
  assert.match(stages[0], /node:24\.24\.0/);
  assert.match(stages[1], /rust:1\.100\.1/);
  assert.match(stages.at(-1), /^--platform=\$TARGETPLATFORM debian:bookworm-slim/);
  assert.ok(!stages.at(-1).includes("node"));
  assert.match(dockerfile, /USER 65534:65534/);
  assert.match(dockerfile, /HEALTHCHECK/);
  assert.match(dockerfile, /baton.*healthcheck/);
  assert.match(dockerfile, /cargo build --release --locked/);
  assert.match(dockerfile, /BATON_SKIP_WEB_BUILD=1/);
  assert.match(dockerfile, /ARG BATON_VERSION/);
  assert.ok(existsSync(join(repoRoot, "LICENSE")));
});

test("source manifests keep placeholder versions and central builds inject the release version", () => {
  const rootPackage = JSON.parse(readFileSync(join(productRoot, "package.json"), "utf8"));
  const consolePackage = JSON.parse(readFileSync(join(productRoot, "web", "package.json"), "utf8"));
  const cargoToml = readFileSync(join(productRoot, "Cargo.toml"), "utf8");
  assert.equal(rootPackage.version, "0.0.0");
  assert.equal(consolePackage.version, "0.0.0");
  assert.match(cargoToml, /^version = "0\.0\.0"$/m);
  assert.match(cargoToml, /^desktop-ui = \[.*"dep:wry".*\]$/m);
  assert.match(readFileSync(join(productRoot, "scripts", "build-helpers.mjs"), "utf8"), /"--features", "desktop-ui"/);
  assert.match(readFileSync(join(productRoot, "build.rs"), "utf8"), /BATON_VERSION/);
  assert.match(readFileSync(join(productRoot, "scripts", "build-desktop.mjs"), "utf8"), /BATON_VERSION|buildBinary\(productRoot, target, version\)/);
});

test("prioritizes no Node runtime or frontend build artifacts in production package metadata", () => {
  const rootPackage = JSON.parse(readFileSync(join(productRoot, "package.json"), "utf8"));
  assert.equal(rootPackage.license, "MIT");
  assert.equal(rootPackage.dependencies, undefined);
});
