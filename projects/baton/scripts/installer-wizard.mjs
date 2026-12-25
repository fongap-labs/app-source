import { spawn, spawnSync } from "node:child_process";
import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { installDesktop, resolveDesktopPaths, uninstallDesktop } from "./desktop-install.mjs";

const MAX_BODY_BYTES = 64 * 1024;

function escapeHtml(value) {
  return String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function tokenMatches(candidate, expected) {
  if (typeof candidate !== "string") return false;
  const left = Buffer.from(candidate);
  const right = Buffer.from(expected);
  return left.length === right.length && timingSafeEqual(left, right);
}

function sendJson(res, status, payload) {
  res.writeHead(status, { "content-type": "application/json; charset=utf-8" });
  res.end(JSON.stringify(payload));
}

function readBody(req) {
  return new Promise((resolveBody, rejectBody) => {
    let size = 0;
    const chunks = [];
    req.on("data", (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        rejectBody(new Error("request body too large"));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => resolveBody(Buffer.concat(chunks).toString("utf8")));
    req.on("error", () => rejectBody(new Error("request read failed")));
  });
}

function optionalPath(value) {
  if (typeof value !== "string" || value.trim() === "") return undefined;
  return resolve(value.trim());
}

function renderPage({ nonce, defaults }) {
  const defaultsJson = JSON.stringify(defaults).replaceAll("<", "\\u003c");
  return `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Baton 安装向导</title>
<style nonce="${nonce}">
:root { color-scheme: light dark; --brand: #005A9C; }
* { box-sizing: border-box; }
body { margin: 0; font-family: "Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", system-ui, sans-serif; background: #f5f6f8; color: #15171b; line-height: 1.5; }
main { max-width: 760px; margin: 32px auto; padding: 0 16px 40px; }
header { display: flex; align-items: center; gap: 12px; margin-bottom: 20px; }
.logo { width: 36px; height: 36px; border-radius: 8px; background: var(--brand); color: #fff; display: grid; place-items: center; font-weight: 700; }
h1 { margin: 0; font-size: 22px; }
h2 { margin: 0 0 12px; font-size: 16px; }
p { margin: 0 0 12px; color: #4a515c; font-size: 14px; }
.card { background: #fff; border: 1px solid #e2e5ea; border-radius: 12px; padding: 20px; margin-bottom: 16px; box-shadow: 0 1px 4px rgba(21,23,27,.06); }
label { display: block; font-size: 13px; font-weight: 600; margin: 12px 0 4px; }
input[type=text] { width: 100%; min-height: 34px; padding: 6px 10px; border: 1px solid #c9cfd8; border-radius: 6px; font: inherit; font-size: 13px; background: #fff; color: #15171b; }
.check { display: flex; align-items: center; gap: 8px; font-weight: 500; margin-top: 14px; }
.actions { display: flex; gap: 8px; margin-top: 16px; flex-wrap: wrap; }
button { min-height: 34px; padding: 0 14px; border-radius: 6px; border: 1px solid #c9cfd8; background: #fff; color: #15171b; font: inherit; font-size: 13px; font-weight: 600; cursor: pointer; }
button.primary { background: var(--brand); border-color: var(--brand); color: #fff; }
button.danger { color: #c92f35; }
button:disabled { opacity: .55; cursor: not-allowed; }
pre { margin: 12px 0 0; padding: 12px; border-radius: 8px; background: #eef1f5; font-size: 12px; white-space: pre-wrap; overflow-wrap: anywhere; min-height: 20px; }
@media (prefers-color-scheme: dark) {
  body { background: #0f1115; color: #eef2f6; }
  p { color: #9aa3ae; }
  .card { background: #171a1f; border-color: #2a2f36; }
  input[type=text] { background: #1f2329; color: #eef2f6; border-color: #3a4049; }
  button { background: #1f2329; color: #eef2f6; border-color: #3a4049; }
  pre { background: #1f2329; }
}
</style>
</head>
<body>
<main>
<header><div class="logo">B</div><div><h1>Baton 安装向导</h1><p>本页面只在本机运行，用于安装或卸载 Baton。</p></div></header>
<section class="card">
<h2>安装 Baton</h2>
<p>选择解压目录与安装位置。默认保留用户数据目录。</p>
<label for="sourceDir">解压目录（包含 bin/）</label>
<input id="sourceDir" type="text" value="${escapeHtml(defaults.sourceDir)}">
<label for="installDir">安装目录</label>
<input id="installDir" type="text" value="${escapeHtml(defaults.installDir)}">
<label for="dataDir">数据目录</label>
<input id="dataDir" type="text" value="${escapeHtml(defaults.dataDir)}">
<label for="configPath">配置文件路径（可选）</label>
<input id="configPath" type="text" value="">
<label class="check"><input id="autostart" type="checkbox"> 开机自动启动</label>
<div class="actions"><button class="primary" id="installBtn">安装</button></div>
<pre id="installResult" aria-live="polite"></pre>
</section>
<section class="card">
<h2>卸载 Baton</h2>
<p>默认只删除程序与开机启动入口，保留数据。勾选后才会同时删除数据目录。</p>
<label for="uninstallDir">安装目录</label>
<input id="uninstallDir" type="text" value="${escapeHtml(defaults.installDir)}">
<label for="uninstallDataDir">数据目录</label>
<input id="uninstallDataDir" type="text" value="${escapeHtml(defaults.dataDir)}">
<label class="check"><input id="purgeData" type="checkbox"> 同时删除数据目录</label>
<div class="actions"><button class="danger" id="uninstallBtn">卸载</button></div>
<pre id="uninstallResult" aria-live="polite"></pre>
</section>
</main>
<script nonce="${nonce}">
const defaults = ${defaultsJson};
const token = new URLSearchParams(location.search).get("token") || "";
async function callApi(path, payload, button, output) {
  button.disabled = true;
  output.textContent = "处理中…";
  try {
    const response = await fetch(path, {
      method: "POST",
      headers: { "content-type": "application/json", "x-wizard-token": token },
      body: JSON.stringify(payload)
    });
    const data = await response.json();
    output.textContent = JSON.stringify(data, null, 2);
  } catch (error) {
    output.textContent = String(error);
  } finally {
    button.disabled = false;
  }
}
const byId = (id) => document.getElementById(id);
byId("installBtn").addEventListener("click", () => callApi("/api/install", {
  sourceDir: byId("sourceDir").value.trim(),
  installDir: byId("installDir").value.trim(),
  dataDir: byId("dataDir").value.trim(),
  configPath: byId("configPath").value.trim(),
  autostart: byId("autostart").checked
}, byId("installBtn"), byId("installResult")));
byId("uninstallBtn").addEventListener("click", () => callApi("/api/uninstall", {
  installDir: byId("uninstallDir").value.trim(),
  dataDir: byId("uninstallDataDir").value.trim(),
  purgeData: byId("purgeData").checked
}, byId("uninstallBtn"), byId("uninstallResult")));
</script>
</body>
</html>`;
}

export async function startWizardServer({
  host = "127.0.0.1",
  port = 0,
  env = process.env,
  platform = process.platform,
  sourceDir,
  installDir,
  dataDir,
  run = spawnSync,
  token = randomBytes(24).toString("hex"),
} = {}) {
  if (host !== "127.0.0.1" && host !== "localhost" && host !== "::1") {
    throw new RangeError("installer wizard must bind to a loopback address");
  }
  const defaults = {
    sourceDir: resolve(sourceDir || resolve(dirname(fileURLToPath(import.meta.url)), "..")),
    installDir: resolveDesktopPaths({ platform, env, installDir, dataDir }).installDir,
    dataDir: resolveDesktopPaths({ platform, env, installDir, dataDir }).dataDir,
  };
  const server = createServer(async (req, res) => {
    const url = new URL(req.url || "/", "http://127.0.0.1");
    res.setHeader("cache-control", "no-store");
    res.setHeader("x-content-type-options", "nosniff");
    res.setHeader("referrer-policy", "no-referrer");
    if (req.method === "GET" && url.pathname === "/") {
      if (!tokenMatches(url.searchParams.get("token"), token)) {
        res.writeHead(403, { "content-type": "text/plain; charset=utf-8" });
        res.end("Forbidden");
        return;
      }
      const nonce = randomBytes(16).toString("base64");
      res.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "content-security-policy": `default-src 'none'; style-src 'nonce-${nonce}'; script-src 'nonce-${nonce}'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
      });
      res.end(renderPage({ nonce, defaults }));
      return;
    }
    if (req.method === "POST" && (url.pathname === "/api/install" || url.pathname === "/api/uninstall")) {
      if (!tokenMatches(req.headers["x-wizard-token"], token)) {
        sendJson(res, 403, { ok: false, error: "forbidden" });
        return;
      }
      if (!String(req.headers["content-type"] || "").toLowerCase().startsWith("application/json")) {
        sendJson(res, 415, { ok: false, error: "content-type must be application/json" });
        return;
      }
      try {
        const raw = await readBody(req);
        const body = JSON.parse(raw || "{}");
        if (body === null || typeof body !== "object" || Array.isArray(body)) {
          sendJson(res, 400, { ok: false, error: "invalid request body" });
          return;
        }
        if (url.pathname === "/api/install") {
          if (typeof body.sourceDir !== "string" || body.sourceDir.trim() === "") {
            throw new Error("source directory is required");
          }
          const result = installDesktop({
            platform,
            env,
            sourceDir: resolve(body.sourceDir.trim()),
            installDir: optionalPath(body.installDir),
            dataDir: optionalPath(body.dataDir),
            configPath: optionalPath(body.configPath),
            autostart: body.autostart === true,
            run,
          });
          sendJson(res, 200, { ok: true, result: { binaryPath: result.binaryPath, version: result.version, dataDir: result.dataDir, autostart: result.manifest.autostart } });
        } else {
          const result = uninstallDesktop({
            platform,
            env,
            installDir: optionalPath(body.installDir),
            dataDir: optionalPath(body.dataDir),
            purgeData: body.purgeData === true,
            run,
          });
          sendJson(res, 200, { ok: true, result });
        }
      } catch (error) {
        sendJson(res, 400, { ok: false, error: error.message });
      }
      return;
    }
    res.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
    res.end("Not Found");
  });
  await new Promise((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    server.listen(port, host, resolveListen);
  });
  const address = server.address();
  const actualPort = typeof address === "object" && address ? address.port : port;
  return {
    server,
    token,
    url: `http://${host}:${actualPort}/?token=${token}`,
    close: () => new Promise((resolveClose) => server.close(resolveClose)),
  };
}

export function openDefaultBrowser(url, platform = process.platform, spawnFn = spawn) {
  const options = { detached: true, stdio: "ignore" };
  let child;
  if (platform === "win32") child = spawnFn("cmd", ["/c", "start", "", url], options);
  else if (platform === "darwin") child = spawnFn("open", [url], options);
  else child = spawnFn("xdg-open", [url], options);
  child.on("error", () => {});
  child.unref();
}

function parseArgs(argv) {
  const options = { host: "127.0.0.1", port: 0, sourceDir: undefined, installDir: undefined, dataDir: undefined, open: true };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    if (flag === "--no-open") options.open = false;
    else if (flag === "--port") {
      const value = Number(argv[index + 1]);
      if (!Number.isInteger(value) || value < 0 || value > 65535) throw new RangeError("invalid --port");
      options.port = value;
      index += 1;
    } else if (flag === "--host") {
      options.host = argv[index + 1];
      if (!options.host) throw new RangeError("missing --host");
      index += 1;
    } else if (["--source", "--install-dir", "--data-dir"].includes(flag)) {
      const value = argv[index + 1];
      if (!value) throw new RangeError(`missing ${flag}`);
      index += 1;
      if (flag === "--source") options.sourceDir = resolve(value);
      else if (flag === "--install-dir") options.installDir = resolve(value);
      else options.dataDir = resolve(value);
    } else {
      throw new RangeError(`unknown argument: ${flag}`);
    }
  }
  return options;
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const wizard = await startWizardServer(options);
  process.stdout.write(`Baton installer wizard: ${wizard.url}\n`);
  if (options.open) openDefaultBrowser(wizard.url);
  process.on("SIGINT", async () => {
    await wizard.close();
    process.exit(0);
  });
}

const isMain =
  process.argv[1] !== undefined &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`);
    process.exit(64);
  });
}
