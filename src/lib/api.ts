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
  ClaudeAuth,
  ConsoleStatus,
  DocInfo,
  ExportFormat,
  ExportOptions,
  ExportProgress,
  ExportReport,
  OpSpec,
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
  setClaudeAuth(mode: ClaudeAuth): Promise<void>;
  /** Runs `ant` to check the sign-in; can take a few seconds. */
  claudeConsoleStatus(): Promise<ConsoleStatus>;
  /** Opens a terminal window running `ant auth login`. */
  claudeConsoleLogin(): Promise<void>;
  saveRecipe(path: string, recipe: Recipe): Promise<void>;
  loadRecipe(path: string): Promise<Recipe>;

  /** File dialogs. Resolve to null when the user cancels. */
  pickImage(): Promise<string | null>;
  pickRecipeToOpen(): Promise<string | null>;
  pickRecipeSavePath(defaultPath: string): Promise<string | null>;
  pickExportPath(defaultPath: string, format: ExportFormat): Promise<string | null>;

  onExportProgress(cb: (p: ExportProgress) => void): Promise<Unlisten>;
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
  setClaudeAuth: (mode) => invoke<void>("set_claude_auth", { mode }),
  claudeConsoleStatus: () => invoke<ConsoleStatus>("claude_console_status"),
  claudeConsoleLogin: () => invoke<void>("claude_console_login"),
  saveRecipe: (path, recipe) => invoke<void>("save_recipe", { path, recipe }),
  loadRecipe: (path) => invoke<Recipe>("load_recipe", { path }),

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
