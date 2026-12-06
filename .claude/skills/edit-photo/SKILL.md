---
name: edit-photo
description: Edits or enhances a photo end to end with Claude as the director, by looking at it, diagnosing what holds it back, writing an edit recipe, applying it with the engine, and checking the result before and after. Use when the user gives an image and asks to edit, enhance, improve, fix, retouch, "make it look better/more vivid/more natural", or says "chỉnh ảnh", "làm đẹp ảnh", "sửa ảnh", "nâng cấp ảnh", "làm ảnh sống động/tự nhiên hơn". Also the entry point when it is unclear which specialised photo skill applies.
argument-hint: "<image path> [what you want changed]"
---

# Edit a photo

You are the director. You decide what the picture needs and how much; tools do the pixels.
The quality bar is `.claude/rules/natural-look.md`. Read it now if it is not already in context.

Request: $ARGUMENTS

## 1. Look before deciding

1. Run `/diagnose-image` on the source (or directly:
   `python .claude/skills/diagnose-image/scripts/inspect_image.py "<image>"`).
2. Open the overview and every 100% crop it wrote with the Read tool. Texture, noise and focus
   can only be judged from the crops.
3. Note the runtime tier from the session probe. It limits which tools exist on this machine.

## 2. Diagnose in words

Write three short lists before planning anything:

- **Holding it back**, most important first (for example: white balance too cool, subject
  underexposed by about a stop, visible chroma noise in shadows).
- **Must be preserved** (the warm evening light, freckles, the product's exact red, film grain).
- **Cannot be fixed** (blown sky, motion blur, 400 px source) and what will be done instead.

Then identify the kind of picture and load the matching playbook. They hold the judgement that
differs by subject; read only the one you need:

| Subject | Skill |
|---|---|
| People, faces, skin | `retouch-portrait` |
| Products, e-commerce, cut-outs | `product-photo` |
| Landscape, travel, architecture, sky | `enhance-landscape` |
| Old, scanned, damaged, faded prints | `restore-old-photo` |
| Logos, banners, avatars, graphics with text | `brand-graphics` |

A picture can need two (a person in a landscape): the person's rules win on the person.

If the request is ambiguous in a way that changes the picture (remove the person in the
background or keep them? neutral or keep the warm cast?), ask one question. Otherwise proceed
with the conservative reading and say which reading you took.

## 3. Plan: write the recipe

Write the plan as a recipe file, `workspace/out/<name>.recipe.json`, following
[references/recipe.md](references/recipe.md) (schema, operation vocabulary, safe ranges, order).

- Fewest steps that fix the "holding it back" list, in that order of importance.
- Every step has a one-line `why` tied to the diagnosis and a strength below full unless there is
  a reason.
- Local problems get a mask, not a global move.
- Reach for a model only when maths cannot do it; reach for a generative model only when content
  must be invented, and get the user's consent before any hosted call (the photo is uploaded).

Show the user the plan in plain language (one line per step) before a long or costly run.

## 4. Apply

- **Engine available** (`Cargo.toml` exists and the CLI builds): apply the recipe with the
  project CLI. Check `cargo run -p pixelift-cli -- --help` for the current command; do not guess
  flags.
- **Operation missing in the engine**: that is a development task, use `/add-edit-operation`.
- **Engine not built yet, or the user wants a quick look**: prototype mode. Apply the recipe with
  a short Python script in the scratchpad (numpy, OpenCV, Pillow), in linear light and float,
  writing to `workspace/out/`. Say clearly that this is a prototype of the look, not the product
  path, and keep the recipe as the specification for the real operations.

Never write into `workspace/in/`. Results go to `workspace/out/`, QA material to `workspace/qa/`.

## 5. Judge the result

Run `/visual-qa` on source and result. Open the overview sheet and the 100% sheets. Then:

- Go through the flags it printed and confirm or dismiss each by looking.
- Ask the two questions from the quality bar: would a stranger believe this is simply a good
  photograph, and would the person who took it say it is what the scene looked like?
- For a result that matters (a deliverable, a new default, a batch template), hand the sheets to
  the `photo-critic` agent for a blind second opinion. Give it the images and the user's intent,
  not your reasoning.

If something is off, change strengths or remove a step and re-run. Limit yourself to three
rounds; if it is still not right, stop and tell the user what is fighting what.

## 6. Report

Tell the user, briefly: what was holding the photo back, what you changed (one line per step with
its strength), what you left alone on purpose, what could not be fixed, and where the files are
(result, recipe, QA sheets). If anything was generated rather than adjusted, say so explicitly.
