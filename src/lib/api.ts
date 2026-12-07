// Single gateway to the backend. Inside the Tauri shell this talks to the Rust
// commands; in a plain browser (no __TAURI_INTERNALS__) it lazily loads the mock
// from ./mock so the whole UI can be exercised at http://localhost:1420.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { IMAGE_EXTENSIONS } from "./format";
import { decodePreview } from "./preview";
import type {
  AiSettings,
  AssistantRequest,
  AssistantResult,
  BlurResult,
  ClaudeCheck,
  DocInfo,
  ExportFormat,
  ExportOptions,
  ExportProgress,
  ExportReport,
  LayerResult,
  ModelProgress,
  ModelsInfo,
  OpSpec,
  Placement,
  RemoveResult,
  PlanResult,
  PreviewImage,
  Recipe,
  RuntimeProfile,
} from "./types";

export type Unlisten = () => void;

export type DropEvent =
  | { type: "hover" }
  | { type: "leave" }
  | { type: "drop"; paths: string[] };

export interface Backend {
  /** True for the in-browser mock; lets the UI offer a sample photo. */
  readonly isMock: boolean;

  opsSchema(): Promise<OpSpec[]>;
  openImage(path: string): Promise<DocInfo>;
  previewOriginal(): Promise<PreviewImage>;
  renderPreview(recipe: Recipe): Promise<PreviewImage>;
  autoEnhance(): Promise<PlanResult>;
  /** 10–120 s. Rejects with a string message. */
  assistantRequest(request: AssistantRequest, recipe: Recipe): Promise<AssistantResult>;
  /** Reverts the last generative edit; rejects when there is none. */
  aiUndo(): Promise<DocInfo>;
  exportImage(recipe: Recipe, path: string, options: ExportOptions): Promise<ExportReport>;
  runtimeProfile(): Promise<RuntimeProfile>;
  aiSettings(): Promise<AiSettings>;
  /** provider = "claude" or a ProviderInfo.id; an empty key clears it. */
  setProviderKey(provider: string, key: string): Promise<void>;
  /** models is keyed by "claude" or provider id; an empty string means "use the default". */
  setAiOptions(imageProvider: string, models: Record<string, string>): Promise<void>;
  /** Sends one tiny request through the Claude Code CLI; takes a few seconds. */
  claudeCheck(): Promise<ClaudeCheck>;
  /** Opens a terminal window running `claude setup-token`. */
  claudeSetupToken(): Promise<void>;
  saveRecipe(path: string, recipe: Recipe): Promise<void>;
  loadRecipe(path: string): Promise<Recipe>;

  /** Local models: status, download (progress via onModelProgress), cancel, remove. */
  modelsStatus(): Promise<ModelsInfo>;
  modelDownload(id: string): Promise<void>;
  modelCancel(id: string): Promise<void>;
  modelRemove(id: string): Promise<void>;
  /** Move or restyle the subject the assistant inserted last. */
  placeLayer(placement: Placement): Promise<LayerResult>;
  /** Make the last background blur stronger or weaker (0..1), without running the models again. */
  setBackgroundBlur(amount: number): Promise<BlurResult>;
  /** Remove what the user painted, on this machine, without Claude. */
  removePainted(maskPngBase64: string): Promise<RemoveResult>;

  /** File dialogs. Resolve to null when the user cancels. */
  pickImage(): Promise<string | null>;
  pickRecipeToOpen(): Promise<string | null>;
  pickRecipeSavePath(defaultPath: string): Promise<string | null>;
  pickExportPath(defaultPath: string, format: ExportFormat): Promise<string | null>;

  onExportProgress(cb: (p: ExportProgress) => void): Promise<Unlisten>;
  onModelProgress(cb: (p: ModelProgress) => void): Promise<Unlisten>;
  /** What a long assistant task is doing now (Vietnamese). */
  onAssistantStage(cb: (stage: string) => void): Promise<Unlisten>;
  onFileDrop(cb: (e: DropEvent) => void): Promise<Unlisten>;
}

export const EXPORT_EXTENSIONS: Record<ExportFormat, string> = {
  jpeg: "jpg",
  png: "png",
  webp: "webp",
};

const EXPORT_FILTERS: Record<ExportFormat, { name: string; extensions: string[] }> = {
  jpeg: { name: "JPEG", extensions: ["jpg", "jpeg"] },
  png: { name: "PNG", extensions: ["png"] },
  webp: { name: "WebP", extensions: ["webp"] },
};

const tauriBackend: Backend = {
  isMock: false,

  opsSchema: () => invoke<OpSpec[]>("ops_schema"),
  openImage: (path) => invoke<DocInfo>("open_image", { path }),
  previewOriginal: async () => decodePreview(await invoke<unknown>("preview_original")),
  renderPreview: async (recipe) => decodePreview(await invoke<unknown>("render_preview", { recipe })),
  autoEnhance: () => invoke<PlanResult>("auto_enhance"),
  assistantRequest: (request, recipe) =>
    invoke<AssistantResult>("assistant_request", { request, recipe }),
  aiUndo: () => invoke<DocInfo>("ai_undo"),
  exportImage: (recipe, path, options) =>
    invoke<ExportReport>("export_image", { recipe, path, options }),
  runtimeProfile: () => invoke<RuntimeProfile>("runtime_profile"),
  aiSettings: () => invoke<AiSettings>("ai_settings"),
  setProviderKey: (provider, key) => invoke<void>("set_provider_key", { provider, key }),
  setAiOptions: (imageProvider, models) =>
    invoke<void>("set_ai_options", { imageProvider, models }),
  claudeCheck: () => invoke<ClaudeCheck>("claude_check"),
  claudeSetupToken: () => invoke<void>("claude_setup_token"),
  saveRecipe: (path, recipe) => invoke<void>("save_recipe", { path, recipe }),
  loadRecipe: (path) => invoke<Recipe>("load_recipe", { path }),
  modelsStatus: () => invoke<ModelsInfo>("models_status"),
  modelDownload: (id) => invoke<void>("model_download", { id }),
  modelCancel: (id) => invoke<void>("model_cancel", { id }),
  modelRemove: (id) => invoke<void>("model_remove", { id }),
  placeLayer: (placement) => invoke<LayerResult>("place_layer", { placement }),
  setBackgroundBlur: (amount) => invoke<BlurResult>("set_background_blur", { amount }),
  removePainted: (maskPngBase64) => invoke<RemoveResult>("remove_painted", { maskPngBase64 }),

  pickImage: async () => {
    const res = await open({
      multiple: false,
      directory: false,
      title: "Mở ảnh",
      filters: [{ name: "Ảnh", extensions: IMAGE_EXTENSIONS }],
    });
    return typeof res === "string" ? res : null;
  },
  pickRecipeToOpen: async () => {
    const res = await open({
      multiple: false,
      directory: false,
      title: "Mở công thức",
      filters: [{ name: "Công thức Pixelift", extensions: ["json"] }],
    });
    return typeof res === "string" ? res : null;
  },
  pickRecipeSavePath: (defaultPath) =>
    save({
      title: "Lưu công thức",
      defaultPath,
      filters: [{ name: "Công thức Pixelift", extensions: ["json"] }],
    }),
  pickExportPath: (defaultPath, format) =>
    save({ title: "Xuất ảnh", defaultPath, filters: [EXPORT_FILTERS[format]] }),

  onExportProgress: (cb) => listen<ExportProgress>("export-progress", (e) => cb(e.payload)),
  onModelProgress: (cb) => listen<ModelProgress>("model-progress", (e) => cb(e.payload)),
  onAssistantStage: (cb) => listen<string>("assistant-stage", (e) => cb(e.payload)),
  onFileDrop: (cb) =>
    getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "drop") cb({ type: "drop", paths: p.paths });
      else if (p.type === "leave") cb({ type: "leave" });
      else cb({ type: "hover" });
    }),
};

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

let backendPromise: Promise<Backend> | null = null;

/** Resolve the backend once. The mock is a separate chunk, only fetched outside Tauri. */
export function getBackend(): Promise<Backend> {
  if (!backendPromise) {
    backendPromise = isTauri()
      ? Promise.resolve(tauriBackend)
      : import("./mock").then((m) => m.createMockBackend());
  }
  return backendPromise;
}
