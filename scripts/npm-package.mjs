#!/usr/bin/env node
"use strict";

// Builds the npm packages for a release.
//
//   node scripts/npm-package.mjs --mode platform --version 0.1.0 \
//     --target x86_64-pc-windows-msvc --binary target/.../evofast.exe
//
//   node scripts/npm-package.mjs --mode main --version 0.1.0
//
// `--mode all` requires --target and --binary and writes both packages.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TEMPLATE = path.join(ROOT, "npm", "evofast");

const TARGETS = {
  "x86_64-unknown-linux-gnu": { name: "@evofast/linux-x64", os: "linux", cpu: "x64", exe: "" },
  "x86_64-unknown-linux-musl": { name: "@evofast/linux-x64", os: "linux", cpu: "x64", exe: "" },
  "aarch64-unknown-linux-gnu": { name: "@evofast/linux-arm64", os: "linux", cpu: "arm64", exe: "" },
  "aarch64-unknown-linux-musl": { name: "@evofast/linux-arm64", os: "linux", cpu: "arm64", exe: "" },
  "x86_64-apple-darwin": { name: "@evofast/darwin-x64", os: "darwin", cpu: "x64", exe: "" },
  "aarch64-apple-darwin": { name: "@evofast/darwin-arm64", os: "darwin", cpu: "arm64", exe: "" },
  "x86_64-pc-windows-msvc": { name: "@evofast/win32-x64", os: "win32", cpu: "x64", exe: ".exe" },
};

function fail(message) {
  console.error(`npm-package: ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const args = {};
  for (let index = 0; index < argv.length; index += 1) {
    const key = argv[index];
    if (!key.startsWith("--")) fail(`unexpected argument ${key}`);
    const value = argv[index + 1];
    if (value === undefined || value.startsWith("--")) fail(`missing value for ${key}`);
    args[key.slice(2)] = value;
    index += 1;
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));
const mode = args.mode || "all";
if (!["main", "platform", "all"].includes(mode)) fail(`unknown mode ${mode}`);

const version = args.version;
if (!version || !/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version)) {
  fail("pass --version X.Y.Z");
}
const outRoot = path.resolve(ROOT, args.out || path.join("dist", "npm"));

const repository = {
  type: "git",
  url: "git+https://github.com/evofasthq/evofast-cli.git",
};

function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
}

function buildMain() {
  const destination = path.join(outRoot, "evofast");
  fs.rmSync(destination, { recursive: true, force: true });
  fs.cpSync(TEMPLATE, destination, {
    recursive: true,
    filter: (source) => !source.includes(`node_modules`),
  });

  const manifestPath = path.join(destination, "package.json");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  manifest.version = version;
  manifest.repository = repository;
  manifest.optionalDependencies = Object.fromEntries(
    Object.values(TARGETS).map((target) => [target.name, version]),
  );
  writeJson(manifestPath, manifest);

  const rootReadme = path.join(ROOT, "README.md");
  if (fs.existsSync(rootReadme)) {
    fs.copyFileSync(rootReadme, path.join(destination, "README.md"));
  }
  const rootLicense = path.join(ROOT, "LICENSE");
  if (fs.existsSync(rootLicense)) {
    fs.copyFileSync(rootLicense, path.join(destination, "LICENSE"));
  }
  writeJson(path.join(destination, "package.json"), manifest);
  console.log(`built ${manifest.name}@${version} in ${destination}`);
}

function buildPlatform(target, binary) {
  const spec = TARGETS[target];
  if (!spec) fail(`unknown target ${target}; known: ${Object.keys(TARGETS).join(", ")}`);
  if (!binary) fail("pass --binary for platform packages");
  const binaryPath = path.resolve(ROOT, binary);
  if (!fs.existsSync(binaryPath)) fail(`binary not found: ${binaryPath}`);

  const destination = path.join(outRoot, spec.name);
  fs.rmSync(destination, { recursive: true, force: true });
  const binDir = path.join(destination, "bin");
  fs.mkdirSync(binDir, { recursive: true });
  const targetBinary = path.join(binDir, `evofast${spec.exe}`);
  fs.copyFileSync(binaryPath, targetBinary);
  fs.chmodSync(targetBinary, 0o755);

  const manifest = {
    name: spec.name,
    version,
    description: `Native evofast binary for ${spec.os}/${spec.cpu}`,
    license: "MIT",
    repository,
    os: [spec.os],
    cpu: [spec.cpu],
    files: ["bin"],
    preferUnplugged: true,
    publishConfig: { access: "public", provenance: true },
  };
  const rootLicense = path.join(ROOT, "LICENSE");
  if (fs.existsSync(rootLicense)) {
    fs.copyFileSync(rootLicense, path.join(destination, "LICENSE"));
  }
  writeJson(path.join(destination, "package.json"), manifest);
  console.log(`built ${manifest.name}@${version} in ${destination}`);
}

if (mode === "main" || mode === "all") buildMain();
if (mode === "platform" || mode === "all") {
  buildPlatform(args.target, args.binary);
}
