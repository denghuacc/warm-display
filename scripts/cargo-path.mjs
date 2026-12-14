import { existsSync } from "node:fs";
import { join } from "node:path";

// Tauri shells out to `cargo`. A terminal opened before Rust was installed
// still has the old PATH, so any script that starts Tauri must add rustup's
// cargo directory first.
const separator = process.platform === "win32" ? ";" : ":";
const cargoName = process.platform === "win32" ? "cargo.exe" : "cargo";

function pathKeyFor(env) {
  return Object.keys(env).find((key) => key.toUpperCase() === "PATH") ?? "PATH";
}

/** Rustup's bin directories, most explicit first. */
function cargoBinDirs(env) {
  const dirs = [];
  const cargoHome = env.CARGO_HOME?.trim();
  if (cargoHome) {
    dirs.push(join(cargoHome, "bin"));
  }
  const home = env.USERPROFILE?.trim() || env.HOME?.trim();
  if (home) {
    dirs.push(join(home, ".cargo", "bin"));
  }
  return dirs;
}

/**
 * Adds a rustup bin directory to `env.PATH` when cargo is not already there.
 * Returns false when no candidate directory contains cargo.
 */
export function ensureCargoOnPath(env = process.env) {
  const pathKey = pathKeyFor(env);
  const entries = (env[pathKey] ?? "").split(separator).filter(Boolean);
  if (entries.some((entry) => existsSync(join(entry, cargoName)))) {
    return true;
  }

  const cargoBin = cargoBinDirs(env).find((dir) =>
    existsSync(join(dir, cargoName)),
  );
  if (!cargoBin) {
    return false;
  }

  env[pathKey] = [cargoBin, ...entries].join(separator);
  return true;
}

export const cargoMissingMessage =
  "cargo not found. Install Rust from https://rustup.rs or add its bin directory to PATH.";
