---
name: update-goldens
description: Regenerates golden reference images after an intentional change to image output, showing every old-versus-new pair for approval before anything is overwritten. Run only by the user.
argument-hint: "[test name or pattern]"
disable-model-invocation: true
---

# Update golden images

Goldens are the record of what the engine's output is supposed to look like. Overwriting them
makes a change permanent and invisible to every later test, so each one is reviewed.

Scope: $ARGUMENTS (all failing goldens if empty)

## Steps

1. **Establish why they changed.** Run the golden tests and list the failures. For each, name
   the commit or change responsible. A golden that changed for no identified reason is a bug to
   investigate, not a file to update.
2. **Render the new outputs to a temporary directory** (the scratchpad), not over the goldens.
3. **Compare each pair** with
   `python .claude/skills/visual-qa/scripts/compare.py "<old golden>" "<new output>" --out <dir> --label <test>`
   and open the sheets.
4. **Present a table to the user**: test, cause, measured delta, your verdict (better, neutral,
   worse) with one line of reasoning, and the sheet paths. Mark anything where the new output is
   worse or merely different without a reason.
5. **Wait for the user's decision** on which to accept. Do not proceed on your own judgement.
6. **Overwrite only the approved ones.** The `guard-originals` hook blocks writes under
   `tests/golden/` unless the environment variable `PIXELIFT_UPDATE_GOLDENS=1` is set for the
   command doing the write; set it for that command only. Use the test harness's update mode if
   it has one rather than copying files by hand.
7. **Re-run the tests** and report the real result.
8. **Summarise** what changed and why, for the commit message. Rejected changes stay as failing
   tests and are reported as open problems.

Never loosen a comparison tolerance as a substitute for this review.
