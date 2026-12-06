// PreToolUse(Write|Edit|NotebookEdit|Bash|PowerShell): source photos are immutable.
//   workspace/in/**   user originals      - never written, moved or deleted by Claude
//   tests/golden/**   reference outputs   - only regenerated through /update-goldens
// Also blocks the two commands that most often destroy pixels by accident:
// ImageMagick `mogrify` without -path, and writing an output over its own input.
import { readInput, relToProject, norm, deny, failOpen } from "./lib.mjs";

const ORIGINALS = /^workspace\/in(\/|$)/i;
const GOLDENS = /^tests\/golden(\/|$)/i;

// Verbs that modify or remove what they are pointed at.
const DESTRUCTIVE =
  /(^|[\s;&|(])(rm|rmdir|del|erase|rd|mv|move|ren|rename|truncate|shred|Remove-Item|ri|Move-Item|mi|Rename-Item|rni|Clear-Content|clc|Set-Content|sc|Out-File|Add-Content|ac|mogrify|exiftool|jpegoptim|optipng|oxipng|pngquant)(\.exe)?(\s|$)/i;
const REDIRECT_INTO = (dir) => new RegExp(`>{1,2}\\s*["']?[^"'|;&]*${dir}`, "i");
const MENTIONS = (dir) => new RegExp(`(^|[\\s"'=(/\\\\])${dir}([/\\\\"'\\s]|$)`, "i");

failOpen(() => {
  const input = readInput();
  const tool = String(input.tool_name || "");
  const ti = input.tool_input || {};

  if (tool === "Write" || tool === "Edit" || tool === "NotebookEdit") {
    const rel = relToProject(ti.file_path || ti.notebook_path, input);
    if (!rel) return;
    if (ORIGINALS.test(rel)) {
      deny(
        `${rel} is inside workspace/in/, which holds the user's original photos and is read-only. ` +
          "Write results to workspace/out/ and QA material to workspace/qa/.",
      );
    }
    if (GOLDENS.test(rel) && process.env.PIXELIFT_UPDATE_GOLDENS !== "1") {
      deny(
        `${rel} is a golden reference. Changing it silently would hide a regression. ` +
          "If the new output really is better, the user runs /update-goldens, which reviews each change.",
      );
    }
    return;
  }

  if (tool === "Bash" || tool === "PowerShell") {
    const cmd = String(ti.command || "");
    if (!cmd) return;
    const flat = norm(cmd);

    for (const [name, dir, why] of [
      ["workspace/in", "workspace/in", "the user's original photos"],
      ["tests/golden", "tests/golden", "golden reference outputs"],
    ]) {
      if (!MENTIONS(dir).test(flat)) continue;
      if (name === "tests/golden" && process.env.PIXELIFT_UPDATE_GOLDENS === "1") continue;
      if (DESTRUCTIVE.test(cmd) || REDIRECT_INTO(dir).test(flat)) {
        deny(
          `This command can modify or delete files under ${name}/ (${why}), which is read-only here. ` +
            "Copy the file to workspace/out/ or the scratchpad first and operate on the copy. " +
            "If the user explicitly asked for this change, tell them the exact command to run themselves.",
        );
      }
    }

    if (/(^|[\s;&|(])mogrify(\.exe)?\s/i.test(cmd) && !/\s-path\s/i.test(cmd)) {
      deny(
        "`mogrify` overwrites its input files in place. Use `magick <in> ... <out>` with a separate " +
          "output path, or pass `-path <output-dir>`.",
      );
    }
  }
});
