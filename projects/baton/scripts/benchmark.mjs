import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { performance } from "node:perf_hooks";

const productRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const binaryArg = args.indexOf("--binary");
const binary =
  binaryArg >= 0 && args[binaryArg + 1]
    ? resolve(args[binaryArg + 1])
    : join(productRoot, "target", "release", process.platform === "win32" ? "baton.exe" : "baton");

const mockResponse = JSON.stringify({
  id: "chatcmpl-bench",
  object: "chat.completion",
  model: "bench-model",
  choices: [{ index: 0, message: { role: "assistant", content: "ok" }, finish_reason: "stop" }],
  usage: { prompt_tokens: 8, completion_tokens: 2, total_tokens: 10 },
});

function startMock() {
  return new Promise((resolveMock) => {
    const server = createServer((request, response) => {
      request.resume();
      request.on("end", () => {
        response.writeHead(200, { "content-type": "application/json" });
        response.end(mockResponse);
      });
    });
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      resolveMock({ server, port: address.port });
    });
  });
}

function percentile(sorted, target) {
  const index = Math.min(sorted.length - 1, Math.floor(sorted.length * target));
  return sorted[index] ?? 0;
}

function summarize(values) {
  const sorted = [...values].sort((left, right) => left - right);
  return {
    samples: sorted.length,
    p50_ms: Number(percentile(sorted, 0.5).toFixed(3)),
    p95_ms: Number(percentile(sorted, 0.95).toFixed(3)),
    p99_ms: Number(percentile(sorted, 0.99).toFixed(3)),
    mean_ms: Number((sorted.reduce((total, value) => total + value, 0) / Math.max(1, sorted.length)).toFixed(3)),
  };
}

function readRssKb(pid) {
  if (process.platform === "win32") {
    const result = spawnSync("tasklist", ["/FI", `PID eq ${pid}`, "/FO", "CSV", "/NH"], {
      encoding: "utf8",
    });
    const line = (result.stdout || "").trim().split(/\r?\n/)[0] ?? "";
    const columns = line.split('","').map((value) => value.replaceAll('"', ""));
    const memory = columns[4] ?? "";
    return Number.parseInt(memory.replace(/[^0-9]/g, ""), 10) || 0;
  }
  const status = spawnSync("cat", [`/proc/${pid}/status`], { encoding: "utf8" });
  const match = /VmRSS:\s+(\d+) kB/.exec(status.stdout || "");
  return match ? Number.parseInt(match[1], 10) : 0;
}

async function waitForListening(child) {
  return new Promise((resolveListening, rejectListening) => {
    let output = "";
    let errorOutput = "";
    const timeout = setTimeout(() => {
      rejectListening(new Error(`Baton did not start: ${errorOutput}`));
      child.kill();
    }, 15000);
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      output += chunk;
      const match = output.match(/Baton listening on (http:\/\/127\.0\.0\.1:(\d+))/);
      if (match) {
        clearTimeout(timeout);
        resolveListening({ base: match[1], port: Number(match[2]) });
      }
    });
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk) => {
      errorOutput += chunk;
    });
  });
}

async function measure(url, init, count) {
  const latencies = [];
  for (let index = 0; index < count; index += 1) {
    const start = performance.now();
    const response = await fetch(url, init);
    if (index === 0) {
      if (!response.ok) {
        throw new Error(`Benchmark request failed: ${response.status}`);
      }
    }
    await response.arrayBuffer();
    latencies.push(performance.now() - start);
  }
  return summarize(latencies);
}

async function main() {
  const mock = await startMock();
  const tempDir = mkdtempSync(join(productRoot, "target", "benchmark-"));
  const dataDir = join(tempDir, "data");
  const configPath = join(tempDir, "config.json");
  const adminToken = "benchmark-admin-token";
  const gatewayKey = "benchmark-gateway-key";
  writeFileSync(
    configPath,
    JSON.stringify({
      schema_version: 1,
      privacy: { enabled: false },
      storage: { persist_usage: false },
      routing: { max_attempts: 1 },
      upstreams: [
        {
          id: "mock",
          protocol: "openai",
          base_url: `http://127.0.0.1:${mock.port}/v1`,
          models: ["bench-model"],
        },
      ],
    }),
  );
  const mockBody = JSON.stringify({ model: "bench-model", messages: [{ role: "user", content: "hi" }] });
  const direct = await measure(
    `http://127.0.0.1:${mock.port}/v1/chat/completions`,
    { method: "POST", headers: { "content-type": "application/json" }, body: mockBody },
    200,
  );
  const startedAt = performance.now();
  const child = spawn(binary, ["--config", configPath, "--host", "127.0.0.1", "--port", "0"], {
    cwd: productRoot,
    env: {
      ...process.env,
      BATON_ADMIN_TOKEN: adminToken,
      BATON_GATEWAY_KEY: gatewayKey,
      BATON_DATA_DIR: dataDir,
      BATON_LOG: "error",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  try {
    const { base } = await waitForListening(child);
    const startupMs = Number((performance.now() - startedAt).toFixed(1));
    const rssIdleKb = readRssKb(child.pid);
    const health = await measure(`${base}/healthz`, undefined, 500);
    const rssAfterHealthKb = readRssKb(child.pid);
    const gateway = await measure(
      `${base}/v1/chat/completions`,
      {
        method: "POST",
        headers: {
          "content-type": "application/json",
          authorization: `Bearer ${gatewayKey}`,
        },
        body: mockBody,
      },
      200,
    );
    const rssAfterGatewayKb = readRssKb(child.pid);
    const output = {
      platform: process.platform,
      node: process.version,
      binary,
      startup_ms: startupMs,
      rss_idle_kb: rssIdleKb,
      rss_after_health_kb: rssAfterHealthKb,
      rss_after_gateway_kb: rssAfterGatewayKb,
      direct_mock: direct,
      health: health,
      gateway_overhead_including_mock: gateway,
    };
    process.stdout.write(`${JSON.stringify(output, null, 2)}\n`);
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    mock.server.close();
    rmSync(tempDir, { recursive: true, force: true });
  }
}

main().catch((error) => {
  process.stderr.write(`${error.stack ?? error.message}\n`);
  process.exit(1);
});
