# Hosted image-edit provider contracts

**Read from the official documentation on 2026-12-06** through a summarising fetch, so field
names and values were checked but the JSON below is reconstructed, not copied. **[U]** marks what
was not found in the docs that day. None of this could be exercised against the live APIs when
the provider layer was written (no keys were available): the first real call with each provider
is the real test. Re-read the docs before changing this code.

## Google Gemini image models ("Nano Banana")

Docs: `https://aistudio.google.com/docs/image-generation`, `.../docs/interactions`,
`https://aistudio.google.com/api-reference/interactions-api`.

- Models: `gemini-nano-banana-2.1` (recommended default), `gemini-3.1-flash-lite-image` (cheapest,
  weak with several references), `gemini-3-pro-image` (premium), `gemini-3.1-flash-image`
  (previous). `gemini-2.5-flash-image` is deprecated.
- `POST https://generativelanguage.googleapis.com/v1beta/interactions`
  Headers: `x-goog-api-key: <key>`, `Content-Type: application/json`.

```json
{"model":"gemini-nano-banana-2.1",
 "input":[
  {"type":"text","text":"Image 1 is the base photo. ..."},
  {"type":"image","mime_type":"image/jpeg","data":"<base64 base>"},
  {"type":"image","mime_type":"image/png","data":"<base64 reference>"}],
 "store":false}
```

- Optional `response_format`: `{"type":"image","mime_type":"image/jpeg","aspect_ratio":"3:2","image_size":"2K"}`
  (`1K`/`2K`/`4K`). **Omit it and the output size matches the input image**, which is what an
  edit wants. Only JPEG output is documented.
- `store` defaults to true (retained by Google): always send `"store": false`.
- Response: `{"status":"completed","steps":[{"type":"thought",...},{"type":"model_output","content":[{"type":"text","text":"..."},{"type":"image","mime_type":"image/jpeg","data":"<base64>"}]}]}`.
  Status values: `in_progress`, `requires_action`, `completed`, `failed`, `cancelled`,
  `incomplete`, `requires_continuation`. Take the image from `steps[type=model_output].content[type=image]`.
- Refusal shape is [U]: treat "completed with no image" or `failed`/`incomplete` as a refusal and
  show any text part. HTTP error body is [U]: parse `error.message` defensively.
- Inputs: png, jpeg, webp, heic, heif; whole request under 20 MB; up to 14 images. No mask input.
- Outputs carry a SynthID watermark. Price about $0.034 (1K), $0.05 (2K), $0.11 (4K). No free tier.

## OpenAI Images API (edits)

Docs: `https://developers.openai.com/api/reference/resources/images`,
`https://developers.openai.com/api/docs/guides/image-generation`.

- Models: `gpt-image-2.6-sunburst` (default, editing precision), `gpt-image-2.6-flare` (fast),
  `gpt-image-2.5-sunburst`/`-flare`, `gpt-image-2`, `gpt-image-1.5`, `gpt-image-1-mini`.
  `gpt-image-1` is shut down.
- `POST https://api.openai.com/v1/images/edits`, `Authorization: Bearer <key>`. JSON body form:

```json
{"model":"gpt-image-2.6-sunburst","prompt":"...",
 "images":[{"image_url":"data:image/png;base64,..."},{"image_url":"data:image/jpeg;base64,..."}],
 "mask":{"image_url":"data:image/png;base64,..."},
 "size":"auto","quality":"high","output_format":"png","n":1}
```

- `images`: 1–16, the first is the one edited. `size`: `auto`, `1024x1024`, `1536x1024`,
  `1024x1536`. `quality`: `low`/`medium`/`high`/`auto`. `output_format`: `png` (default),
  `webp`, `jpeg`. Do not send `input_fidelity` (rejected on current models) or `response_format`.
- Mask: same format and size as the first image, must have an alpha channel, applies to the first
  image, and is **advisory only** ("may not follow its exact shape"). Transparent = edit area is
  the long-standing convention [U today].
- Response: `{"created":0,"data":[{"b64_json":"..."}], ...}`. Always base64.
- Errors [U on those pages]: standard `{"error":{"message","type","param","code"}}`; moderation is
  historically HTTP 400 with `code: "moderation_blocked"`.
- Can take up to 2 minutes: use a timeout of at least 180 s. Organisation verification may be
  required. Outputs carry C2PA credentials. Price roughly $0.05 (medium) to $0.21 (high) at 1024².
- This family re-synthesises the whole frame: compositing back locally is essential.

## Black Forest Labs (FLUX 3.1 Image)

Docs: `https://docs.bfl.ml/llms.txt`, `.../flux_3_1/flux31_image_edit.md`,
`.../api_integration/integration_guidelines.md`.

- `POST https://api.bfl.ai/v1/flux-3.1-image`, headers `x-key: <key>`, `Content-Type: application/json`.

```json
{"prompt":"Add the man from image 2 standing on the left of image 1",
 "images":["data:image/jpeg;base64,...","data:image/jpeg;base64,..."],
 "mask":"data:image/png;base64,...",
 "aspect_ratio":"match_first_image","resolution":"match_first_image",
 "output_format":"png","mode":"quality","safety_tolerance":2}
```

- The schema rejects unknown fields (HTTP 422). There is no `seed`.
- `images`: up to 10 (9 with a mask), 20 MB each, URL or base64 (data URI shown for the mask; raw
  base64 for images is [U], so send data URIs).
- `mask`: **white may change, black is locked pixel-identically to the first image**, grey
  blends; same aspect ratio as the first image. The only provider documenting exact preservation.
- `mode`: `fast` or `quality`. `output_format`: `jpeg` (default) or `png`.
- Submit response: `{"id":"...","polling_url":"...","cost":...}`. Then `GET <polling_url>` with
  `x-key` (use the returned URL, do not build one) about every 0.5–1 s.
- Poll body: `{"id","status","result","progress","details"}`. Status: `Pending`, `Reasoning`,
  `Generating`, `Ready`, `Error`, `Request Moderated`, `Content Moderated`, `Task not found`
  (sample code also checks `Failed`). On `Ready`, `result.sample` is a signed URL valid for 10
  minutes: download immediately.
- Errors: 400, 402 (no credits), 403, 422 (`{"detail":[{"loc","msg","type"}]}`), 429, 5xx.
  Moderation: `details: {"Moderation Reasons": [...]}`.
- Price: $0.015 (fast) / $0.03 (quality) at 1K, more at 2K and 4K.

## Which to use

- **No mask, hard semantic edit (insert a person from a reference photo):** OpenAI leads the
  editing leaderboards on the check date; Gemini 2.1 is the cheaper alternative. Both regenerate
  the full frame, so Pixelift derives a change mask and composites only that region back.
- **With a user mask:** BFL FLUX 3.1 honours the mask exactly.
- Every provider's refusal is surfaced as "blocked by the provider's safety filter" plus whatever
  reason or text it returned.
