#!/usr/bin/env node
// Brand scrub audit: fail when any legacy identity marker appears in the tree.
// Runs outside git; skips dependency and build-output directories.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..");
const SKIP_DIRS = new Set([
  "node_modules",
  ".git",
  "dist",
  "dist-gateway",
  "build",
  "target",
  ".nsh",
  "coverage",
]);

// Word-boundary prefixes keep identifiers like `imageOnlyUris` from matching `yuri`.
const FORBIDDEN = [
  /\byuri/i,
  /\byee94/i,
  /\byuriai/i,
  /\bopenchamber/i,
  /\bbohdan/i,
  /\btria?pitsyn/i,
  /\bZYRSdnwwKA/,
  /\bwyy\.xb/i,
  /\byee\.wang/i,
  /\bxiaobe\.top/i,
  /\buseyuri\.top/i,
  /testflight\.apple\.com\/join/,
  /github\.com\/yee94/,
];

const decoder = new TextDecoder("utf-8", { fatal: true });
const violations = [];

function walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) walk(join(dir, entry.name));
      continue;
    }
    if (!entry.isFile()) continue;
    const full = join(dir, entry.name);
    // This script necessarily contains the forbidden patterns it checks for.
    if (full.endsWith(join("scripts", "audit-brand.mjs"))) continue;
    if (/\byuri|\byee94|\byuriai|\bopenchamber/i.test(entry.name)) {
      violations.push(`${full}: filename`);
      continue;
    }
    let text;
    try {
      text = decoder.decode(readFileSync(full));
    } catch {
      continue;
    }
    for (const pattern of FORBIDDEN) {
      const match = text.match(pattern);
      if (match) {
        const line = text.slice(0, match.index).split("\n").length;
        violations.push(`${full}:${line}: ${match[0]}`);
      }
    }
  }
}

walk(ROOT);
if (violations.length > 0) {
  console.error(`brand audit failed: ${violations.length} violation(s)`);
  for (const v of violations.slice(0, 100)) console.error(`  ${v}`);
  process.exit(1);
}
console.log("brand audit passed");
