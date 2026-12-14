import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { cargoMissingMessage, ensureCargoOnPath } from "./cargo-path.mjs";

// Wrapper for `bun run tauri ...` so dev and build both run with cargo on
// PATH even when the terminal predates the Rust installation.
const root = fileURLToPath(new URL("..", import.meta.url));

const cargoCommands = new Set([
  "dev",
  "build",
  "bundle",
  "run",
  "test",
  "android",
  "ios",
]);

const cargoFound = ensureCargoOnPath();
if (cargoCommands.has(process.argv[2]) && !cargoFound) {
  console.error(cargoMissingMessage);
  process.exit(1);
}

const result = spawnSync(
  process.execPath,
  ["x", "--package", "@tauri-apps/cli", "tauri", ...process.argv.slice(2)],
  {
    cwd: root,
    stdio: "inherit",
  },
);

if (result.error) {
  console.error(result.error.message);
  process.exit(1);
}
process.exit(result.status ?? 1);
