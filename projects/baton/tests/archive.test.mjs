import assert from "node:assert/strict";
import { test } from "node:test";
import { gunzipSync, inflateRawSync } from "node:zlib";
import { createTarGz, createZip, crc32 } from "../scripts/archive.mjs";

function readTarGz(buffer) {
  const tar = gunzipSync(buffer);
  const entries = new Map();
  let offset = 0;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every((byte) => byte === 0)) break;
    const name = header.subarray(0, 100).toString("utf8").replace(/\0.*$/, "");
    const size = Number.parseInt(header.subarray(124, 136).toString("ascii").replace(/\0.*$/, ""), 8);
    const mode = Number.parseInt(header.subarray(100, 108).toString("ascii").replace(/\0.*$/, ""), 8);
    const checksum = Number.parseInt(header.subarray(148, 156).toString("ascii").replace(/\0.*$/, "").trim(), 8);
    let sum = 0;
    for (let index = 0; index < 512; index += 1) {
      sum += index >= 148 && index < 156 ? 32 : header[index];
    }
    assert.equal(checksum, sum, `tar checksum for ${name}`);
    const data = tar.subarray(offset + 512, offset + 512 + size);
    entries.set(name, { data: Buffer.from(data), mode });
    offset += 512 + Math.ceil(size / 512) * 512;
  }
  return entries;
}

function readZip(buffer) {
  const endOffset = buffer.length - 22;
  assert.equal(buffer.readUInt32LE(endOffset), 0x06054b50);
  const count = buffer.readUInt16LE(endOffset + 10);
  const directoryOffset = buffer.readUInt32LE(endOffset + 16);
  const entries = new Map();
  let cursor = directoryOffset;
  for (let index = 0; index < count; index += 1) {
    assert.equal(buffer.readUInt32LE(cursor), 0x02014b50);
    const method = buffer.readUInt16LE(cursor + 10);
    const checksum = buffer.readUInt32LE(cursor + 16);
    const compressedSize = buffer.readUInt32LE(cursor + 20);
    const nameLength = buffer.readUInt16LE(cursor + 28);
    const localOffset = buffer.readUInt32LE(cursor + 42);
    const name = buffer.subarray(cursor + 46, cursor + 46 + nameLength).toString("utf8");
    assert.equal(buffer.readUInt32LE(localOffset), 0x04034b50);
    const localNameLength = buffer.readUInt16LE(localOffset + 26);
    const dataStart = localOffset + 30 + localNameLength;
    const body = buffer.subarray(dataStart, dataStart + compressedSize);
    const data = method === 8 ? inflateRawSync(body) : body;
    assert.equal(crc32(data), checksum);
    entries.set(name, { data, method });
    cursor += 46 + nameLength;
  }
  return entries;
}

test("tar.gz writer emits deterministic readable archives with modes", () => {
  const entries = [
    { name: "Baton/src/b.mjs", data: "export const b = 2;\n" },
    { name: "Baton/bin/baton", data: "#!/bin/sh\n", mode: 0o755 },
    { name: "Baton/package.json", data: '{"name":"baton"}\n' },
  ];
  const first = createTarGz(entries);
  const second = createTarGz([...entries].reverse());
  assert.ok(first.equals(second), "entry order must not change the archive bytes");
  assert.equal(first[0], 0x1f);
  assert.equal(first[1], 0x8b);
  const parsed = readTarGz(first);
  assert.deepEqual([...parsed.keys()], ["Baton/bin/baton", "Baton/package.json", "Baton/src/b.mjs"]);
  assert.equal(parsed.get("Baton/bin/baton").mode, 0o755);
  assert.equal(parsed.get("Baton/src/b.mjs").data.toString("utf8"), "export const b = 2;\n");
});

test("zip writer emits deterministic readable archives with deflate and store", () => {
  const entries = [
    { name: "Baton/bin/baton.cmd", data: "@echo off\r\n" },
    { name: "Baton/src/repeat.mjs", data: "const x = 1;\n".repeat(40), mode: 0o755 },
  ];
  const first = createZip(entries);
  const second = createZip([...entries].reverse());
  assert.ok(first.equals(second));
  assert.equal(first.readUInt32LE(0), 0x04034b50);
  const parsed = readZip(first);
  assert.deepEqual([...parsed.keys()], ["Baton/bin/baton.cmd", "Baton/src/repeat.mjs"]);
  assert.equal(parsed.get("Baton/bin/baton.cmd").data.toString("utf8"), "@echo off\r\n");
  assert.equal(parsed.get("Baton/src/repeat.mjs").data.toString("utf8"), "const x = 1;\n".repeat(40));
  assert.equal(parsed.get("Baton/src/repeat.mjs").method, 8);
});

test("archive writers reject invalid paths, duplicates and empty inputs", () => {
  for (const entries of [
    [],
    "entries",
    [null],
    [{ name: "/absolute", data: "x" }],
    [{ name: "../escape", data: "x" }],
    [{ name: "a//b", data: "x" }],
    [{ name: "a\\b", data: "x" }],
    [{ name: "a", data: "x" }, { name: "a", data: "y" }],
    [{ name: "a", data: "x", mode: 0o1000 }],
  ]) {
    assert.throws(() => createTarGz(entries), /archive entries|archive entry|duplicate/i);
    assert.throws(() => createZip(entries), /archive entries|archive entry|duplicate/i);
  }
  assert.throws(() => createTarGz([{ name: `${"a".repeat(101)}`, data: "x" }]), /too long/);
});
