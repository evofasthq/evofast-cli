#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");
const { existsSync } = require("node:fs");
const path = require("node:path");

const PACKAGES = {
  "linux-x64": "@evofast/linux-x64",
  "linux-arm64": "@evofast/linux-arm64",
  "darwin-x64": "@evofast/darwin-x64",
  "darwin-arm64": "@evofast/darwin-arm64",
  "win32-x64": "@evofast/win32-x64",
};

const key = `${process.platform}-${process.arch}`;
const packageName = PACKAGES[key];

if (!packageName) {
  console.error(
    `evofast does not ship a binary for ${process.platform}/${process.arch}.`,
  );
  process.exit(1);
}

let packageDir;
try {
  packageDir = path.dirname(require.resolve(`${packageName}/package.json`));
} catch {
  console.error(
    `The ${packageName} package is missing. Reinstall evofast with optional dependencies enabled.`,
  );
  process.exit(1);
}

const binary = path.join(
  packageDir,
  "bin",
  process.platform === "win32" ? "evofast.exe" : "evofast",
);

if (!existsSync(binary)) {
  console.error(`The ${packageName} package does not contain its binary.`);
  process.exit(1);
}

const result = spawnSync(binary, process.argv.slice(2), {
  stdio: "inherit",
  env: process.env,
});

if (result.error) {
  console.error(`Could not start evofast: ${result.error.message}`);
  process.exit(1);
}

if (result.signal) {
  process.kill(process.pid, result.signal);
}
process.exit(result.status ?? 1);
