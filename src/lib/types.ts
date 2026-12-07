// Shapes shared with the Rust backend. Field names mirror the IPC contract exactly.

export type ParamSpec = {
  name: string;
  label: string;
  min: number;
  max: number;
  default: number;
  step: number;
};

export type OpSpec = {
  op: string;
  label: string;
  group: string;
  description: string;
  params: ParamSpec[];
};

export type Step = {
  op: string;
  params: Record<string, number>;
  /** 0..1 */
  strength: number;
  enabled: boolean;
  why?: string | null;
};

export type Recipe = {
  version: 1;
  intent?: string | null;
  seed: number;
  steps: Step[];
};

export type Stats = {
  l_mean: number;
  l_p1: number;
  l_p50: number;
  l_p99: number;
  clip_highlights_pct: number;
  clip_shadows_pct: number;
  chroma_mean: number;
  noise_sigma: number;
  cast_a: number;
  cast_b: number;
};

export type DocInfo = {
  path: string;
  file_name: string;
  width: number;
  height: number;
  megapixels: number;
  format: string;
  bit_depth: number;
  icc: string | null;
  has_alpha: boolean;
  exif: Record<string, string>;
  preview_width: number;
  preview_height: number;
  stats: Stats;
  /** Vietnamese sentences. */
  hints: string[];
  /** Changes with every change to the photo's pixels (a token, not a count). */
  revision: number;
  /** How many AI edits the photo holds now; undo lowers it. */
  ai_edits: number;
};

export type PlanSource = "auto" | "claude";

export type PlanResult = {
  recipe: Recipe;
  summary: string;
  cannot_fix: string[];
  source: PlanSource;
};

export type Gpu = { name: string; vram_mb: number };

export type RuntimeProfile = {
  tier: "T0" | "T1" | "T2" | "T3";
  tier_label: string;
  gpus: Gpu[];
  adapters: string[];
  cpu: string;
  cores: number;
  ram_gb: number;
  claude_key_set: boolean;
  version: string;
};

export type ExportFormat = "jpeg" | "png" | "webp";

export type ExportOptions = {
  format: ExportFormat;
  /** 1..100, JPEG only. */
  quality: number;
  long_edge: number | null;
  keep_metadata: boolean;
};

export type ExportReport = {
  path: string;
  width: number;
  height: number;
  bytes: number;
  millis: number;
};

export type ExportProgress = { done: number; total: number };

/** A decoded preview frame: straight-alpha sRGB RGBA8. */
export type PreviewImage = {
  width: number;
  height: number;
  data: Uint8ClampedArray<ArrayBuffer>;
};

/** A preview frame plus an offscreen canvas holding it, ready for drawImage. */
export type PreviewFrame = PreviewImage & { canvas: HTMLCanvasElement };

/** Summary of the last plan applied; the step list itself is derived from the live recipe. */
export type PlanInfo = {
  summary: string;
  cannot_fix: string[];
  source: PlanSource;
};

export type AssistantRequest = {
  instruction: string;
  reference_paths: string[];
  /** PNG at preview pixel size; white = may change, black = keep. null = no mask. */
  mask_png_base64: string | null;
  /** The conversation so far about this photo, oldest first, without this message. */
  history: Turn[];
};

/** One message of the conversation with the assistant, as Claude reads it back. */
export type Turn = { role: "user" | "assistant"; text: string };

/** What a reply asks the user for; the UI offers the matching action. */
export type AssistantAsk = "reference_image" | "painted_mask" | "answer" | "models" | "image_key";

export type AssistantResult = {
  kind: "adjust" | "generate" | "both" | "local" | "none";
  message: string;
  plan: PlanResult | null;
  info: DocInfo | null;
  provider: string | null;
  model: string | null;
  changed_area_pct: number | null;
  /** Ids of local models the plan needs that are not installed yet. */
  needs_models: string[];
  /** Set after a subject was inserted; `placeLayer` can change it. */
  layer: Placement | null;
  /** Set after the background was blurred: the amount 0..1, which `setBackgroundBlur` can change. */
  blur: number | null;
  /** Where the local models ran: "CPU" or "DirectML". */
  device: string | null;
  /** What the reply asks the user for. */
  asks: AssistantAsk[];
};

/** Where and how an inserted subject sits. Fractions are of the photo. */
export type Placement = {
  x: number;
  foot_y: number;
  height: number;
  flip: boolean;
  /** -1 light from the left, 0 front, 1 from the right. */
  light_x: number;
  /** 0..1 */
  shadow: number;
  /** 0..1 */
  harmonize: number;
  /** EV, -2..2 */
  ev: number;
  /** -1 cooler .. 1 warmer */
  warmth: number;
};

export type LayerResult = { info: DocInfo; placement: Placement; note: string };

export type RemoveResult = { info: DocInfo; message: string };

export type BlurResult = { info: DocInfo; amount: number };

export type ModelStatus = {
  id: string;
  label: string;
  purpose: string;
  file: string;
  bytes: number;
  licence: string;
  source: string;
  installed: boolean;
  /** "CPU" / "DirectML" once loaded; null before. */
  device: string | null;
};

export type ModelsInfo = {
  models: ModelStatus[];
  folder: string;
  gpu_note: string | null;
};

export type ModelProgress = { id: string; done: number; total: number };

export type ProviderInfo = {
  id: string;
  label: string;
  key_set: boolean;
  model: string;
  default_model: string;
  note: string;
  key_url: string;
};

export type ModelChoice = { id: string; hint: string };

/** Result of a test request through the Claude Code CLI. */
export type ClaudeCheck = { model: string; via: "token" | "cli" };

export type AiSettings = {
  claude: {
    /** Claude can be called: the Claude Code CLI is installed. */
    key_set: boolean;
    /** The saved `claude setup-token` token, masked; null when none is saved. */
    token: string | null;
    /** Where the Claude Code CLI was found. */
    cli_path: string | null;
    models: ModelChoice[];
    model: string;
    default_model: string;
  };
  /** Id of the selected image provider. */
  image_provider: string;
  providers: ProviderInfo[];
};
