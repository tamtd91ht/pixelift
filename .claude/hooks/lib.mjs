// Shared helpers for Pixelift hooks.
// Design rules for every hook in this folder:
//   - fail open: an internal error must never block the session (exit 0);
//   - no network, no dependencies, finish in well under a second;
//   - work the same under Git Bash, PowerShell and exec form on Windows.
import { readFileSync } from "node:fs";

/** Read the hook payload from stdin. Returns {} when it is missing or malformed. */
export function readInput() {
  try {
    const raw = readFileSync(0, "utf8");
    return raw.trim() ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

/** Forward slashes, no trailing slash. Hook payloads on Windows carry backslashes. */
export function norm(p) {
  return String(p ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
}

/** Project root, normalised. */
export function projectDir(input) {
  return norm(process.env.CLAUDE_PROJECT_DIR || input?.cwd || process.cwd());
}

/** Path relative to the project root (lower-cased drive-insensitive compare), or null when outside. */
export function relToProject(file, input) {
  const root = projectDir(input);
  const f = norm(file);
  if (!f) return null;
  if (!/^([A-Za-z]:|\/)/.test(f)) return f.replace(/^\.\//, "");
  if (f.toLowerCase().startsWith(root.toLowerCase() + "/")) return f.slice(root.length + 1);
  return null;
}

/** Deny a PreToolUse call with a reason Claude will read. */
export function deny(reason) {
  process.stdout.write(
    JSON.stringify({
      hookSpecificOutput: {
        hookEventName: "PreToolUse",
        permissionDecision: "deny",
        permissionDecisionReason: reason,
      },
    }),
  );
  process.exit(0);
}

/** Add context for Claude without blocking anything. */
export function addContext(hookEventName, text) {
  process.stdout.write(
    JSON.stringify({ hookSpecificOutput: { hookEventName, additionalContext: text } }),
  );
  process.exit(0);
}

/** Run a hook body; any unexpected error is swallowed so the session keeps working. */
export function failOpen(fn) {
  try {
    fn();
  } catch {
    process.exit(0);
  }
  process.exit(0);
}
