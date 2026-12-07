---
paths:
  - "crates/**/director/**"
  - "crates/**/claude/**"
  - "crates/**/planner/**"
  - "prompts/**"
---

# Claude as the director

Claude is the main intelligence of Pixelift. It looks at the photo, understands what the user
wants, decides what to do, and judges whether the result is good. The engine is its hands: it
executes exact, repeatable operations. Other models are tools that Claude chooses to call.

Claude is called only through the Claude Code CLI (`crates/pixelift-director/src/claude_code.rs`):
`claude -p` with stream-json input (images as base64 blocks), `--json-schema` for the plan, no tools,
no settings or MCP, a clean environment, and the user's `claude setup-token` token in
`CLAUDE_CODE_OAUTH_TOKEN`. Model choices are the CLI aliases (opus, sonnet, haiku, fable). Before
changing the prompt or schema, load the `claude-api` skill for image limits and structured output.
Do not write those from memory.

## The loop

1. **See**: the engine gives Claude a downscaled overview, a few 100% crops and measured facts
   (the same things `/diagnose-image` produces).
2. **Diagnose**: what holds this photo back, in order of importance. What must be preserved.
3. **Plan**: an edit recipe, as structured data validated against the engine's operation schema.
4. **Apply**: the engine runs the recipe. Deterministic, seeded, logged.
5. **Judge**: Claude sees before and after side by side plus measured deltas, and either accepts,
   adjusts strengths, or backs a step out. A bounded number of rounds, then stop and report.

## Division of labour

- Claude decides *what* and *how much*. It never returns pixels and never does arithmetic on
  images in its head; anything measurable is measured by the engine and given to it.
- Claude's output is a recipe using only operations and parameter ranges the engine publishes.
  The engine validates and clamps; an unknown operation or out-of-range value is rejected back to
  Claude with the reason, not guessed at.
- Every step carries a one-line reason. The user sees the plan in plain language and can change
  any strength, which is why recipes are data and not prose.
- The critic pass runs with fresh context: it sees the images and the user's intent, not the
  planner's reasoning, so it judges the picture and not the argument.

## Seeing well

- Send an overview small enough to be cheap and crops at true 100% for texture. A downscaled
  image hides noise, halos and waxy skin; never judge texture from the overview.
- Always the same layout: before on the left, after on the right, labelled.
- Tell Claude the facts it cannot see: original pixel size, bit depth, colour profile, ISO, the
  crop's position and scale.
- Vision is good at intent, light, composition and obvious artefacts, and weak at small
  differences in texture. Pair it with measurements (grain ratio, clipping, colour shift, change
  outside the mask, identity distance) and let either one veto.

## Cost, privacy, failure

- The user's photo is sent to the Claude API to be seen. Say so in onboarding, send downscaled
  views rather than originals, and strip metadata from what is sent.
- Cache the long, stable part of the prompt (operation schema, style rules). Batch similar photos
  under one plan where the user wants a consistent set.
- No network, no Claude Code or no token: the app still opens, applies saved recipes and manual sliders, and says
  that the assistant is unavailable. Planning never blocks basic editing.
- Prompts are versioned files under `prompts/`, tested against the golden set like code.
