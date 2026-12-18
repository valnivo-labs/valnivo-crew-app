// Build crew-hands for the Windows installer, under the name Tauri looks for (tauri.windows.conf.json).
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url)), out = join(here, "../../src-tauri/binaries");
// crt-static: a clean Windows has no Visual C++ runtime
execFileSync("cargo", ["build", "--release", "--manifest-path", join(here, "Cargo.toml"), "--target", "x86_64-pc-windows-msvc"], 
  { stdio: "inherit", env: { ...process.env, RUSTFLAGS: "-C target-feature=+crt-static" } });
mkdirSync(out, { recursive: true });
copyFileSync(join(here, "target/x86_64-pc-windows-msvc/release/crew-hands.exe"), join(out, "crew-hands-x86_64-pc-windows-msvc.exe"));
