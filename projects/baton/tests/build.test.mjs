import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { gunzipSync, inflateRawSync } from "node:zlib";
import { createZip } from "../scripts/archive.mjs";
import { parseDockerBuildArgs, buildDocker } from "../scripts/build-docker.mjs";
import { readTarEntries as readDesktopTarEntries, readZipEntries as readDesktopZipEntries } from "../scripts/accept-desktop.mjs";
import { parseDesktopBuildArgs } from "../scripts/build-desktop.mjs";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function withTempDir(run) {
  const directory = mkdtempSync(join(productRoot, ".tmp-build-"));
  try {
    return run(directory);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

function readTarGzEntries(buffer) {
  const tar = gunzipSync(buffer);
  const entries = new Map();
  let offset = 0;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every((byte) => byte === 0)) break;
    const name = header.subarray(0, 100).toString("utf8").replace(/\0.*$/, "");
    const size = Number.parseInt(header.subarray(124, 136).toString("ascii").replace(/\0.*$/, ""), 8);
    entries.set(name, Buffer.from(tar.subarray(offset + 512, offset + 512 + size)));
    offset += 512 + Math.ceil(size / 512) * 512;
  }
  return entries;
}

function readZipEntries(buffer) {
  const endOffset = buffer.length - 22;
  const count = buffer.readUInt16LE(endOffset + 10);
  let cursor = buffer.readUInt32LE(endOffset + 16);
  const entries = new Map();
  for (let index = 0; index < count; index += 1) {
    const method = buffer.readUInt16LE(cursor + 10);
    const compressedSize = buffer.readUInt32LE(cursor + 20);
    const nameLength = buffer.readUInt16LE(cursor + 28);
    const localOffset = buffer.readUInt32LE(cursor + 42);
    const name = buffer.subarray(cursor + 46, cursor + 46 + nameLength).toString("utf8");
    const localNameLength = buffer.readUInt16LE(localOffset + 26);
    const start = localOffset + 30 + localNameLength;
    const body = buffer.subarray(start, start + compressedSize);
    entries.set(name, method === 8 ? inflateRawSync(body) : Buffer.from(body));
    cursor += 46 + nameLength;
  }
  return entries;
}

test("release manifest follows the Action Worker release-build contract", () => {
  const manifest = JSON.parse(readFileSync(join(productRoot, "release.manifest.json"), "utf8"));
  assert.equal(manifest.schema_version, 1);
  assert.equal(manifest.root, "projects/baton");
  assert.equal(manifest.artifact_name, "baton-release");
  assert.equal(manifest.target_repository, "fongap-labs/app-source");
  assert.equal(manifest.release_key, "baton");
  assert.equal(manifest.license_expression, "MIT");
  assert.equal(manifest.node_version_file, ".node-version");
  assert.match(readFileSync(join(productRoot, manifest.node_version_file), "utf8").trim(), /^\d+\.\d+\.\d+$/);
  assert.equal(manifest.python_version_file, "");
  assert.equal(manifest.sbom_asset, "");

  const ids = new Set();
  const assets = new Set();
  for (const build of manifest.builds) {
    assert.match(build.id, /^[a-z0-9]+(?:-[a-z0-9]+)*$/);
    assert.ok(!ids.has(build.id), `duplicate build id ${build.id}`);
    ids.add(build.id);
    assert.ok(["linux-standard", "windows-build"].includes(build.runner_profile));
    assert.equal(build.setup_rust, false);
    assert.ok(existsSync(join(productRoot, build.script)), `missing script ${build.script}`);
    assert.ok(Array.isArray(build.assets) && build.assets.length >= 1);
    for (const asset of build.assets) {
      assert.match(asset, /^[A-Za-z0-9][A-Za-z0-9._-]*$/);
      assert.ok(!assets.has(asset), `duplicate asset ${asset}`);
      assets.add(asset);
    }
    assert.ok(build.assets.includes(build.attest_asset));
  }

  assert.deepEqual(
    manifest.builds.map((build) => build.id),
    ["desktop-linux-x64", "desktop-windows-x64", "docker-linux-x64"]
  );
  assert.equal(manifest.builds[0].acceptance_script, "scripts/accept-desktop.mjs");
  assert.equal(manifest.builds[1].acceptance_script, "scripts/accept-desktop.mjs");
  assert.ok(existsSync(join(productRoot, manifest.builds[0].acceptance_script)));
  const docker = manifest.builds.find((build) => build.id === "docker-linux-x64");
  assert.deepEqual(docker.packaging, {
    type: "container",
    platform: "linux",
    arch: "x64",
    format: "oci",
    product: "Baton",
  });
  assert.deepEqual(docker.assets, ["Baton-linux-x64.oci"]);
});

test("desktop build CLI produces real Linux tar.gz and Windows zip archives", () => {
  withTempDir((outputDir) => {
    const linux = spawnSync(
      process.execPath,
      [
        join(productRoot, "scripts", "build-desktop.mjs"),
        "--target",
        "x86_64-unknown-linux-gnu",
        "--version",
        "1.2.3",
        "--output-dir",
        outputDir,
      ],
      { encoding: "utf8" }
    );
    assert.equal(linux.status, 0, linux.stderr);
    assert.match(linux.stdout, /Built Baton-desktop-linux-x64\.tar\.gz/);
    const tarEntries = readTarGzEntries(readFileSync(join(outputDir, "Baton-desktop-linux-x64.tar.gz")));
    for (const required of [
      "Baton-desktop-linux-x64/package.json",
      "Baton-desktop-linux-x64/VERSION",
      "Baton-desktop-linux-x64/README.md",
      "Baton-desktop-linux-x64/assets/icon.svg",
      "Baton-desktop-linux-x64/src/server.mjs",
      "Baton-desktop-linux-x64/src/client.mjs",
      "Baton-desktop-linux-x64/src/client-app.mjs",
      "Baton-desktop-linux-x64/bin/baton",
    ]) {
      assert.ok(tarEntries.has(required), `missing ${required}`);
    }
    assert.equal(JSON.parse(tarEntries.get("Baton-desktop-linux-x64/package.json").toString("utf8")).version, "1.2.3");
    assert.equal(tarEntries.get("Baton-desktop-linux-x64/VERSION").toString("utf8"), "1.2.3\n");
    assert.match(tarEntries.get("Baton-desktop-linux-x64/bin/baton").toString("utf8"), /src\/server\.mjs/);

    const windows = spawnSync(
      process.execPath,
      [
        join(productRoot, "scripts", "build-desktop.mjs"),
        "--target",
        "x86_64-pc-windows-msvc",
        "--version",
        "1.2.3",
        "--output-dir",
        outputDir,
      ],
      { encoding: "utf8" }
    );
    assert.equal(windows.status, 0, windows.stderr);
    const zipEntries = readZipEntries(readFileSync(join(outputDir, "Baton-desktop-win-x64.zip")));
    assert.ok(zipEntries.has("Baton-desktop-win-x64/bin/baton.cmd"));
    assert.ok(zipEntries.has("Baton-desktop-win-x64/src/server.mjs"));
    assert.ok(zipEntries.has("Baton-desktop-win-x64/assets/icon.svg"));
    assert.match(zipEntries.get("Baton-desktop-win-x64/bin/baton.cmd").toString("utf8"), /src\\server\.mjs/);
  });
});

test("desktop and docker build arguments fail closed on invalid input", () => {
  assert.throws(() => parseDesktopBuildArgs([]), /Usage: build-desktop/);
  assert.throws(
    () => parseDesktopBuildArgs(["--target", "aarch64-unknown-linux-gnu", "--version", "1.2.3", "--output-dir", "x"]),
    /Unsupported desktop build target/
  );
  assert.throws(
    () => parseDesktopBuildArgs(["--target", "x86_64-unknown-linux-gnu", "--version", "v1", "--output-dir", "x"]),
    /Invalid release version/
  );
  assert.throws(() => parseDesktopBuildArgs(["--other", "x"]), /Unknown desktop build argument/);

  const parsed = parseDockerBuildArgs([
    "--target",
    "x86_64-unknown-linux-gnu",
    "--version",
    "1.2.3",
    "--output-dir",
    "out",
  ]);
  assert.equal(parsed.version, "1.2.3");
  assert.throws(
    () => parseDockerBuildArgs(["--target", "x86_64-pc-windows-msvc", "--version", "1.2.3", "--output-dir", "out"]),
    /Unsupported docker build target/
  );
  assert.throws(
    () => parseDockerBuildArgs(["--target", "x86_64-unknown-linux-gnu", "--version", "1.2.3"]),
    /Usage: build-docker/
  );
});

test("docker build script invokes buildx for OCI output and reports missing Docker", () => {
  withTempDir((outputDir) => {
    const calls = [];
    const result = buildDocker({
      target: "x86_64-unknown-linux-gnu",
      version: "1.2.3",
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
    assert.equal(result.asset, "Baton-linux-x64.oci");
    assert.equal(result.bytes, "oci-archive".length);
    assert.equal(calls.length, 3);
    assert.ok(calls.every((call) => call.command === "docker"));
    assert.deepEqual(calls[0].args.slice(0, 6), [
      "buildx",
      "create",
      "--name",
      calls[0].args[3],
      "--driver",
      "docker-container",
    ]);
    assert.deepEqual(calls[1].args.slice(0, 5), ["buildx", "build", "--builder", calls[0].args[3], "--platform"]);
    assert.ok(calls[1].args.includes("linux/amd64"));
    assert.ok(calls[1].args.includes("BATON_VERSION=1.2.3"));
    assert.ok(calls[1].args.some((argument) => argument.endsWith("Dockerfile")));
    assert.deepEqual(calls[2].args, ["buildx", "rm", "--force", calls[0].args[3]]);
    assert.deepEqual(
      JSON.parse(readFileSync(join(outputDir, ".packaging", "recipe.json"), "utf8")),
      { input: "Baton-linux-x64.oci", output: "Baton-linux-x64.oci" }
    );

    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "1.2.3",
          outputDir,
          spawn: () => ({ error: new Error("spawn docker ENOENT"), status: null }),
        }),
      /Docker Buildx builder creation failed: spawn docker ENOENT/
    );
    assert.equal(existsSync(join(outputDir, ".packaging", "recipe.json")), false);
    assert.equal(existsSync(join(outputDir, ".packaging", "Baton-linux-x64.oci")), false);
    const failedBuildCalls = [];
    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "1.2.3",
          outputDir,
          spawn: (_command, args) => {
            failedBuildCalls.push(args);
            return args[1] === "create"
              ? { status: 0, stdout: "", stderr: "" }
              : args[1] === "build"
                ? { status: 1, stdout: "", stderr: "buildx unavailable" }
                : { status: 0, stdout: "", stderr: "" };
          },
        }),
      /Docker buildx failed: buildx unavailable/
    );
    assert.deepEqual(failedBuildCalls[2], ["buildx", "rm", "--force", failedBuildCalls[0][3]]);
    assert.equal(existsSync(join(outputDir, ".packaging", "recipe.json")), false);
    assert.equal(existsSync(join(outputDir, ".packaging", "Baton-linux-x64.oci")), false);

    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "1.2.3",
          outputDir,
          spawn: (_command, args) => {
            if (args[1] === "create") return { status: 0, stdout: "", stderr: "" };
            if (args[1] === "build") return { status: 1, stdout: "", stderr: "original build error" };
            throw new Error("cleanup process failed");
          },
        }),
      /Docker buildx failed: original build error/
    );

    assert.throws(
      () =>
        buildDocker({
          target: "x86_64-unknown-linux-gnu",
          version: "1.2.3",
          outputDir,
          spawn: (_command, args) => {
            if (args[1] === "create") return { status: 0, stdout: "", stderr: "" };
            if (args[1] === "build") {
              const output = args.find((argument) => argument.startsWith("type=oci,dest="));
              writeFileSync(output.slice("type=oci,dest=".length), "oci-archive");
              return { status: 0, stdout: "", stderr: "" };
            }
            throw new Error("cleanup process failed");
          },
        }),
      /Docker Buildx builder cleanup failed: cleanup process failed/
    );
  });
});

test("desktop release acceptance validates and launches the target platform archive", () => {
  withTempDir((outputDir) => {
    const target = process.platform === "win32" ? "x86_64-pc-windows-msvc" : "x86_64-unknown-linux-gnu";
    const build = spawnSync(
      process.execPath,
      [
        join(productRoot, "scripts", "build-desktop.mjs"),
        "--target",
        target,
        "--version",
        "1.2.3",
        "--output-dir",
        outputDir,
      ],
      { encoding: "utf8" }
    );
    assert.equal(build.status, 0, build.stderr);
    const acceptance = spawnSync(
      process.execPath,
      [
        join(productRoot, "scripts", "accept-desktop.mjs"),
        "--target",
        target,
        "--version",
        "1.2.3",
        "--output-dir",
        outputDir,
      ],
      { encoding: "utf8", timeout: 30000 }
    );
    assert.equal(acceptance.status, 0, acceptance.stderr);
    assert.match(acceptance.stdout, /Desktop acceptance passed/);
  });
});

test("desktop Windows archive acceptance rejects case-insensitive path collisions", () => {
  const archive = createZip([
    { name: "Baton-desktop-win-x64/src/client.mjs", data: "first" },
    { name: "Baton-desktop-win-x64/src/CLIENT.mjs", data: "second" },
  ]);
  assert.throws(
    () => readDesktopZipEntries(archive, "Baton-desktop-win-x64"),
    /Windows path case collisions/
  );
});

test("desktop Linux archive acceptance requires an executable launcher mode", () => {
  const outputDir = mkdtempSync(join(productRoot, ".tmp-build-"));
  try {
    const build = spawnSync(
      process.execPath,
      [
        join(productRoot, "scripts", "build-desktop.mjs"),
        "--target",
        "x86_64-unknown-linux-gnu",
        "--version",
        "1.2.3",
        "--output-dir",
        outputDir,
      ],
      { encoding: "utf8" }
    );
    assert.equal(build.status, 0, build.stderr);
    const archive = readFileSync(join(outputDir, "Baton-desktop-linux-x64.tar.gz"));
    const entries = readDesktopTarEntries(archive, "Baton-desktop-linux-x64");
    assert.notEqual(entries.get("Baton-desktop-linux-x64/bin/baton").mode & 0o111, 0);
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
});

test("Dockerfile runs the Baton server as a non-root user", () => {
  const dockerfile = readFileSync(join(productRoot, "Dockerfile"), "utf8");
  assert.match(dockerfile, /^FROM node:24-alpine/m);
  assert.match(dockerfile, /^USER node$/m);
  assert.match(dockerfile, /^CMD \["node", "src\/server\.mjs"\]$/m);
  assert.match(dockerfile, /^COPY src \.\/src$/m);
  assert.match(dockerfile, /^COPY assets \.\/assets$/m);
  assert.match(dockerfile, /BATON_VERSION/);
});
