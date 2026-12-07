import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AdjustmentsPanel } from "./components/AdjustmentsPanel";
import { AssistantPanel, type ChatTurn } from "./components/AssistantPanel";
import { EmptyState } from "./components/EmptyState";
import { ExportDialog } from "./components/ExportDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { ToastStack } from "./components/Toasts";
import { TopBar } from "./components/TopBar";
import { Viewer, type ViewerHandle, type ZoomInfo } from "./components/Viewer";
import { useHistory } from "./hooks/useHistory";
import { usePreviewRenderer } from "./hooks/usePreviewRenderer";
import { useToasts } from "./hooks/useToasts";
import { getBackend, type Backend, type DropEvent } from "./lib/api";
import { errorMessage, fileExt, fileStem, splitPath } from "./lib/format";
import { clearMask, createMask, maskCoveragePct, maskToPngBase64 } from "./lib/mask";
import { toFrame } from "./lib/preview";
import { defaultRecipe, isStepPristine, normaliseRecipe } from "./lib/recipe";
import type {
  AiSettings,
  DocInfo,
  OpSpec,
  Placement,
  PlanInfo,
  PlanResult,
  PreviewFrame,
  Recipe,
  RuntimeProfile,
  Turn,
} from "./lib/types";

/** How many earlier messages go back to Claude with a new one (the director keeps the same limit). */
const HISTORY_TURNS = 12;

const UPLOAD_PREF_KEY = "pixelift.allowUpload";
// Path the browser mock understands as "the built-in sample photo".
const MOCK_SAMPLE_PATH = "mock://sample/anh-mau.jpg";

type Doc = {
  /** Local id, new for every opened image. */
  id: number;
  info: DocInfo;
  /** Bumped whenever the base pixels change (generative edit or its undo). */
  baseNonce: number;
};

function isTextEntry(t: EventTarget | null): boolean {
  if (!(t instanceof HTMLElement)) return false;
  if (t.isContentEditable || t.tagName === "TEXTAREA") return true;
  if (t instanceof HTMLInputElement) return !["range", "checkbox", "radio", "button"].includes(t.type);
  return false;
}

function readUploadPref(): boolean {
  try {
    return window.localStorage.getItem(UPLOAD_PREF_KEY) !== "0";
  } catch {
    return true;
  }
}

export function App() {
  const { toasts, push, dismiss } = useToasts();
  const fail = useCallback((e: unknown) => push("error", errorMessage(e)), [push]);

  // --- boot ----------------------------------------------------------------
  const [backend, setBackend] = useState<Backend | null>(null);
  const [schema, setSchema] = useState<OpSpec[] | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [bootAttempt, setBootAttempt] = useState(0);
  const [profile, setProfile] = useState<RuntimeProfile | null>(null);
  const [ai, setAi] = useState<AiSettings | null>(null);

  useEffect(() => {
    let cancelled = false;
    setBootError(null);
    (async () => {
      try {
        const be = await getBackend();
        const ops = await be.opsSchema();
        if (cancelled) return;
        setBackend(be);
        setSchema(ops);
        // Secondary information: failures here must not block editing.
        be.runtimeProfile().then((p) => !cancelled && setProfile(p), (e) => !cancelled && fail(e));
        be.aiSettings().then((s) => !cancelled && setAi(s), (e) => !cancelled && fail(e));
      } catch (e) {
        if (!cancelled) setBootError(errorMessage(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [bootAttempt, fail]);

  const reloadSettings = useCallback(async () => {
    if (!backend) return;
    const [s, p] = await Promise.all([backend.aiSettings(), backend.runtimeProfile()]);
    setAi(s);
    setProfile(p);
  }, [backend]);

  // --- document ------------------------------------------------------------
  const [doc, setDoc] = useState<Doc | null>(null);
  const [original, setOriginal] = useState<PreviewFrame | null>(null);
  const [opening, setOpening] = useState(false);
  const [plan, setPlan] = useState<PlanInfo | null>(null);
  // The conversation with the assistant about the open photo; a new photo starts a new one.
  const [thread, setThreadState] = useState<ChatTurn[]>([]);
  const threadRef = useRef<ChatTurn[]>([]);
  const turnId = useRef(0);
  const setThread = useCallback((next: ChatTurn[]) => {
    threadRef.current = next;
    setThreadState(next);
  }, []);
  const addTurn = useCallback(
    (turn: Omit<ChatTurn, "id">) => {
      turnId.current += 1;
      setThread([...threadRef.current, { ...turn, id: turnId.current }]);
    },
    [setThread],
  );
  const [layer, setLayer] = useState<Placement | null>(null);
  const [blur, setBlur] = useState<number | null>(null);
  const [stage, setStage] = useState<string | null>(null);
  const history = useHistory();
  const recipe = history.recipe;
  const docCounter = useRef(0);
  const docRef = useRef<Doc | null>(null);
  docRef.current = doc;
  const recipeRef = useRef<Recipe | null>(null);
  recipeRef.current = recipe;
  const openingRef = useRef(false);

  // --- mask / brush --------------------------------------------------------
  const [mask, setMask] = useState<HTMLCanvasElement | null>(null);
  const [maskVersion, setMaskVersion] = useState(0);
  const [maskPct, setMaskPct] = useState(0);
  const [brushOn, setBrushOn] = useState(false);
  const [brushSize, setBrushSize] = useState(60);
  const [brushErase, setBrushErase] = useState(false);

  /** A fresh, empty mask sized to the current base preview. */
  const resetMask = useCallback((info: DocInfo) => {
    setMask(createMask(Math.max(1, info.preview_width), Math.max(1, info.preview_height)));
    setMaskPct(0);
    setMaskVersion((v) => v + 1);
  }, []);

  const onMaskPainted = useCallback(() => {
    if (mask) setMaskPct(maskCoveragePct(mask));
  }, [mask]);

  const onClearMask = useCallback(() => {
    if (!mask) return;
    clearMask(mask);
    setMaskPct(0);
    setMaskVersion((v) => v + 1);
  }, [mask]);

  // --- view state ----------------------------------------------------------
  const viewerRef = useRef<ViewerHandle>(null);
  const [zoom, setZoom] = useState<ZoomInfo>({ percent: 100, fit: true });
  const [split, setSplit] = useState(false);
  const [holdKey, setHoldKey] = useState(false);
  const [holdButton, setHoldButton] = useState(false);
  const holding = holdKey || holdButton;
  const [dragOver, setDragOver] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [uploadAllowed, setUploadAllowed] = useState(readUploadPref);

  const changeUploadAllowed = useCallback((allowed: boolean) => {
    setUploadAllowed(allowed);
    try {
      window.localStorage.setItem(UPLOAD_PREF_KEY, allowed ? "1" : "0");
    } catch {
      // Storage unavailable: the choice still holds for this session.
    }
  }, []);

  const { rendered, busy: renderBusy } = usePreviewRenderer(
    backend,
    doc ? doc.id : null,
    doc ? doc.baseNonce : 0,
    recipe,
    fail,
  );

  // --- opening images ------------------------------------------------------
  const openPath = useCallback(
    async (path: string) => {
      if (!backend || !schema || openingRef.current) return;
      openingRef.current = true;
      setOpening(true);
      try {
        const info = await backend.openImage(path);
        // The backend now holds the new document, so the UI must follow even
        // if fetching the "before" preview fails.
        let frame: PreviewFrame | null = null;
        try {
          frame = toFrame(await backend.previewOriginal());
        } catch (e) {
          push("error", `Không tải được ảnh gốc để so sánh: ${errorMessage(e)}`);
        }
        docCounter.current += 1;
        setOriginal(frame);
        setDoc({ id: docCounter.current, info, baseNonce: 0 });
        history.reset(defaultRecipe(schema));
        setPlan(null);
        setThread([]);
        setLayer(null);
        setBlur(null);
        setBrushOn(false);
        setBrushErase(false);
        resetMask(info);
        setHoldButton(false);
        setHoldKey(false);
      } catch (e) {
        fail(e);
      } finally {
        openingRef.current = false;
        setOpening(false);
      }
    },
    [backend, schema, history, push, fail, resetMask],
  );

  const openDialog = useCallback(async () => {
    if (!backend || openingRef.current) return;
    try {
      const path = await backend.pickImage();
      if (path) await openPath(path);
    } catch (e) {
      fail(e);
    }
  }, [backend, openPath, fail]);

  // --- recipe edits --------------------------------------------------------
  const onAdjust = useCallback(
    (next: Recipe, mode: "transient" | "set") => {
      if (mode === "transient") history.setTransient(next);
      else history.set(next);
    },
    [history],
  );

  const applyRecipe = useCallback(
    (raw: Recipe): boolean => {
      if (!schema) return false;
      const fallbackSeed = recipeRef.current ? recipeRef.current.seed : 0;
      const { recipe: next, dropped } = normaliseRecipe(schema, raw, fallbackSeed);
      if (dropped.length > 0) {
        push("info", `Bỏ qua ${dropped.length} bước không có trong bản này: ${dropped.join(", ")}.`);
      }
      history.set(next);
      return true;
    },
    [schema, history, push],
  );

  const applyPlan = useCallback(
    (result: PlanResult) => {
      if (applyRecipe(result.recipe)) {
        setPlan({ summary: result.summary, cannot_fix: result.cannot_fix ?? [], source: result.source });
      }
    },
    [applyRecipe],
  );

  const resetAll = useCallback(() => {
    if (!schema || !recipeRef.current) return;
    history.set(defaultRecipe(schema, recipeRef.current.seed));
    setPlan(null);
  }, [schema, history]);

  const canResetAll = useMemo(
    () => !!schema && !!recipe && schema.some((spec, i) => recipe.steps[i] !== undefined && !isStepPristine(spec, recipe.steps[i])),
    [schema, recipe],
  );

  // --- assistant -----------------------------------------------------------
  const [autoBusy, setAutoBusy] = useState(false);
  const [assistantBusy, setAssistantBusy] = useState(false);
  const [aiUndoBusy, setAiUndoBusy] = useState(false);
  const [layerBusy, setLayerBusy] = useState(false);
  const [removeBusy, setRemoveBusy] = useState(false);

  // Progress lines from the backend while the assistant or a local model works.
  useEffect(() => {
    if (!backend) return;
    let unlisten: (() => void) | null = null;
    let gone = false;
    void backend.onAssistantStage((s) => setStage(s)).then((u) => {
      if (gone) u();
      else unlisten = u;
    });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, [backend]);

  /** The base image changed in the backend: swap the info in and re-render. */
  const replaceBase = useCallback(
    (docId: number, info: DocInfo) => {
      setDoc((cur) => (cur && cur.id === docId ? { ...cur, info, baseNonce: cur.baseNonce + 1 } : cur));
      resetMask(info);
    },
    [resetMask],
  );

  const runAuto = useCallback(async () => {
    const d = docRef.current;
    if (!backend || !d) return;
    setAutoBusy(true);
    try {
      const result = await backend.autoEnhance();
      if (docRef.current?.id === d.id) applyPlan(result);
    } catch (e) {
      fail(e);
    } finally {
      setAutoBusy(false);
    }
  }, [backend, applyPlan, fail]);

  const runAssistant = useCallback(
    async (instruction: string, referencePaths: string[]) => {
      const d = docRef.current;
      const current = recipeRef.current;
      if (!backend || !d || !current) return;
      history.commit();
      // What Claude reads back: the answered messages so far, without notes and failures.
      const earlier: Turn[] = threadRef.current
        .filter((t) => (t.role === "user" || t.role === "assistant") && !t.error)
        .slice(-HISTORY_TURNS)
        .map((t) => ({ role: t.role as Turn["role"], text: t.text }));
      const masked = mask !== null && maskPct > 0;
      addTurn({ role: "user", text: instruction, refs: referencePaths, masked });
      setAssistantBusy(true);
      setStage(null);
      setBrushOn(false);
      try {
        const result = await backend.assistantRequest(
          {
            instruction,
            reference_paths: referencePaths,
            mask_png_base64: mask ? maskToPngBase64(mask) : null,
            history: earlier,
          },
          current,
        );
        // The user opened another image meanwhile: the answer no longer applies.
        if (docRef.current?.id !== d.id) return;
        addTurn({
          role: "assistant",
          text: result.message,
          asks: result.asks,
          kind: result.kind,
          provider: result.provider,
          model: result.model,
          changed_area_pct: result.changed_area_pct,
          device: result.device,
        });
        // Any change to the base ends the last insert's editability; a new insert brings its own.
        if (result.info || result.layer) setLayer(result.layer);
        if (result.info) setBlur(result.blur);
        if (result.info) replaceBase(d.id, result.info);
        if (result.plan) applyPlan(result.plan);
      } catch (e) {
        // The failure belongs to the conversation, where "Thử lại" can resend the message.
        if (docRef.current?.id === d.id) addTurn({ role: "assistant", text: errorMessage(e), error: true });
        else fail(e);
      } finally {
        setAssistantBusy(false);
        setStage(null);
      }
    },
    [backend, history, mask, maskPct, addTurn, replaceBase, applyPlan, fail],
  );

  const runAiUndo = useCallback(async () => {
    const d = docRef.current;
    if (!backend || !d) return;
    setAiUndoBusy(true);
    try {
      const info = await backend.aiUndo();
      if (docRef.current?.id !== d.id) return;
      replaceBase(d.id, info);
      setLayer(null);
      setBlur(null);
      addTurn({ role: "note", text: "Đã hoàn tác lần chỉnh sửa AI gần nhất." });
    } catch (e) {
      fail(e);
    } finally {
      setAiUndoBusy(false);
    }
  }, [backend, replaceBase, addTurn, fail]);

  // Moving the inserted subject: the newest placement wins, older ones are skipped.
  const pendingPlacement = useRef<Placement | null>(null);
  const placeLayer = useCallback(
    async (placement: Placement) => {
      const d = docRef.current;
      if (!backend || !d) return;
      if (pendingPlacement.current !== null || layerBusy) {
        pendingPlacement.current = placement;
        return;
      }
      setLayerBusy(true);
      let next: Placement | null = placement;
      try {
        while (next) {
          pendingPlacement.current = null;
          const result = await backend.placeLayer(next);
          if (docRef.current?.id !== d.id) return;
          replaceBase(d.id, result.info);
          setLayer(result.placement);
          next = pendingPlacement.current;
        }
      } catch (e) {
        fail(e);
      } finally {
        pendingPlacement.current = null;
        setLayerBusy(false);
      }
    },
    [backend, layerBusy, replaceBase, fail],
  );

  // Re-blurring the background: the newest amount wins, older ones are skipped.
  const pendingBlur = useRef<number | null>(null);
  const changeBlur = useCallback(
    async (amount: number) => {
      const d = docRef.current;
      if (!backend || !d) return;
      if (pendingBlur.current !== null || layerBusy) {
        pendingBlur.current = amount;
        return;
      }
      setLayerBusy(true);
      let next: number | null = amount;
      try {
        while (next !== null) {
          pendingBlur.current = null;
          const result = await backend.setBackgroundBlur(next);
          if (docRef.current?.id !== d.id) return;
          replaceBase(d.id, result.info);
          setBlur(result.amount);
          next = pendingBlur.current;
        }
      } catch (e) {
        fail(e);
      } finally {
        pendingBlur.current = null;
        setLayerBusy(false);
      }
    },
    [backend, layerBusy, replaceBase, fail],
  );

  const removePainted = useCallback(async () => {
    const d = docRef.current;
    const png = mask ? maskToPngBase64(mask) : null;
    if (!backend || !d || !png) return;
    setRemoveBusy(true);
    setStage(null);
    setBrushOn(false);
    // Part of the conversation too, so a follow-up ("bóng vẫn còn") has its context.
    addTurn({ role: "user", text: "Xoá vật trong vùng đã tô.", masked: true, local: true });
    try {
      const result = await backend.removePainted(png);
      if (docRef.current?.id !== d.id) return;
      replaceBase(d.id, result.info);
      setLayer(null);
      setBlur(null);
      addTurn({ role: "assistant", text: result.message, kind: "local", ranLocally: true });
    } catch (e) {
      if (docRef.current?.id === d.id) {
        const text = errorMessage(e);
        addTurn({ role: "assistant", text, error: true, asks: /model/i.test(text) ? ["models"] : [] });
      } else fail(e);
    } finally {
      setRemoveBusy(false);
      setStage(null);
    }
  }, [backend, mask, addTurn, replaceBase, fail]);

  const pickReference = useCallback(async (): Promise<string | null> => {
    if (!backend) return null;
    try {
      return await backend.pickImage();
    } catch (e) {
      fail(e);
      return null;
    }
  }, [backend, fail]);

  // --- recipe files --------------------------------------------------------
  const saveRecipeFile = useCallback(async () => {
    const d = docRef.current;
    const current = recipeRef.current;
    if (!backend || !d || !current) return;
    try {
      const { dir } = splitPath(d.info.path);
      const suggested = `${backend.isMock ? "" : dir}${fileStem(d.info.file_name)}.pixelift.json`;
      const path = await backend.pickRecipeSavePath(suggested);
      if (!path) return;
      await backend.saveRecipe(path, current);
      push("success", `Đã lưu công thức: ${splitPath(path).name}`);
    } catch (e) {
      fail(e);
    }
  }, [backend, push, fail]);

  const loadRecipeFrom = useCallback(
    async (path: string) => {
      if (!backend || !docRef.current) return;
      try {
        const loaded = await backend.loadRecipe(path);
        if (applyRecipe(loaded)) {
          setPlan(null);
          push("success", `Đã áp dụng công thức: ${splitPath(path).name}`);
        }
      } catch (e) {
        fail(e);
      }
    },
    [backend, applyRecipe, push, fail],
  );

  const loadRecipeFile = useCallback(async () => {
    if (!backend || !docRef.current) return;
    try {
      const path = await backend.pickRecipeToOpen();
      if (path) await loadRecipeFrom(path);
    } catch (e) {
      fail(e);
    }
  }, [backend, loadRecipeFrom, fail]);

  // --- drag and drop -------------------------------------------------------
  const dropHandler = useRef<(e: DropEvent) => void>(() => undefined);
  dropHandler.current = (e) => {
    if (e.type === "hover") setDragOver(true);
    else if (e.type === "leave") setDragOver(false);
    else {
      setDragOver(false);
      const path = e.paths[0];
      if (!path || exportOpen || settingsOpen) return;
      if (fileExt(path) === "json") {
        if (docRef.current) void loadRecipeFrom(path);
        else push("info", "Hãy mở một ảnh trước khi áp dụng công thức.");
      } else {
        void openPath(path);
      }
    }
  };

  useEffect(() => {
    if (!backend) return;
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    backend.onFileDrop((e) => dropHandler.current(e)).then(
      (fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      },
      (e) => fail(e),
    );
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, [backend, fail]);

  // --- keyboard ------------------------------------------------------------
  const keys = useRef<(e: KeyboardEvent, down: boolean) => void>(() => undefined);
  keys.current = (e, down) => {
    if (e.key === "\\") {
      // Hold to compare. Released keys must always clear the state.
      if (!down) setHoldKey(false);
      else if (!e.repeat && !isTextEntry(e.target) && !exportOpen && !settingsOpen && doc) setHoldKey(true);
      return;
    }
    if (!down || exportOpen || settingsOpen) return;
    const mod = e.ctrlKey || e.metaKey;
    if (!mod || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === "o") {
      e.preventDefault();
      void openDialog();
    } else if (k === "e") {
      e.preventDefault();
      if (doc) setExportOpen(true);
    } else if (k === "z" || k === "y") {
      // Inside a text field Ctrl+Z belongs to the text, not to the recipe.
      if (isTextEntry(e.target) || !doc) return;
      e.preventDefault();
      if (k === "y" || e.shiftKey) history.redo();
      else history.undo();
    } else if (k === "0") {
      e.preventDefault();
      viewerRef.current?.fit();
    } else if (k === "1") {
      e.preventDefault();
      viewerRef.current?.actual();
    }
  };

  useEffect(() => {
    const down = (e: KeyboardEvent) => keys.current(e, true);
    const up = (e: KeyboardEvent) => keys.current(e, false);
    const blur = () => {
      setHoldKey(false);
      setHoldButton(false);
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", blur);
    };
  }, []);

  // --- render --------------------------------------------------------------
  if (bootError) {
    return (
      <div className="crash" role="alert">
        <h1>Không khởi động được Pixelift</h1>
        <pre className="crash__detail">{bootError}</pre>
        <div className="crash__actions">
          <button type="button" className="btn btn--primary" onClick={() => setBootAttempt((n) => n + 1)}>
            Thử lại
          </button>
        </div>
      </div>
    );
  }

  const ready = backend !== null && schema !== null;
  const hasDoc = ready && doc !== null && recipe !== null;
  const displayed = holding ? original ?? rendered : rendered ?? original;
  const showProxyNote =
    hasDoc && doc !== null && Math.max(doc.info.preview_width, doc.info.preview_height) < Math.max(doc.info.width, doc.info.height);

  return (
    <div className="app">
      <TopBar
        hasDoc={hasDoc}
        fileName={doc ? doc.info.file_name : null}
        opening={opening || !ready}
        canUndo={history.canUndo}
        canRedo={history.canRedo}
        split={split}
        holding={holding}
        zoom={zoom}
        tier={profile ? profile.tier : null}
        tierLabel={profile ? profile.tier_label : null}
        onOpen={() => void openDialog()}
        onExport={() => setExportOpen(true)}
        onUndo={history.undo}
        onRedo={history.redo}
        onHold={setHoldButton}
        onToggleSplit={() => setSplit((s) => !s)}
        onZoomIn={() => viewerRef.current?.zoomBy(1.25)}
        onZoomOut={() => viewerRef.current?.zoomBy(0.8)}
        onZoomFit={() => viewerRef.current?.fit()}
        onZoomActual={() => viewerRef.current?.actual()}
        onSaveRecipe={() => void saveRecipeFile()}
        onLoadRecipe={() => void loadRecipeFile()}
        onSettings={() => setSettingsOpen(true)}
      />

      {!ready ? (
        <main className="loading" role="status">
          <span className="spinner spinner--large" aria-hidden="true" />
          Đang khởi động…
        </main>
      ) : hasDoc && doc && recipe && schema ? (
        <div className="workspace">
          <AssistantPanel
            key={doc.id}
            info={doc.info}
            schema={schema}
            recipe={recipe}
            displayed={displayed}
            ai={ai}
            uploadAllowed={uploadAllowed}
            assistantBusy={assistantBusy}
            autoBusy={autoBusy}
            aiUndoBusy={aiUndoBusy}
            thread={thread}
            stage={stage}
            layer={layer}
            blur={blur}
            layerBusy={layerBusy}
            removeBusy={removeBusy}
            plan={plan}
            brushOn={brushOn}
            brushSize={brushSize}
            brushErase={brushErase}
            maskPct={maskPct}
            onBrushOn={setBrushOn}
            onBrushSize={setBrushSize}
            onBrushErase={setBrushErase}
            onClearMask={onClearMask}
            onPlaceLayer={(pl) => void placeLayer(pl)}
            onBlur={(a) => void changeBlur(a)}
            onRemovePainted={() => void removePainted()}
            onRun={(text, refs) => void runAssistant(text, refs)}
            onClearThread={() => setThread([])}
            onAuto={() => void runAuto()}
            onAiUndo={() => void runAiUndo()}
            onPickReference={pickReference}
            onOpenSettings={() => setSettingsOpen(true)}
          />
          <main className={`stage${dragOver ? " stage--over" : ""}`}>
            <Viewer
              ref={viewerRef}
              docId={doc.id}
              rendered={rendered}
              original={original}
              showOriginal={holding}
              split={split}
              busy={renderBusy || opening}
              showProxyNote={showProxyNote}
              mask={mask}
              maskVersion={maskVersion}
              brush={brushOn ? { size: brushSize, erase: brushErase } : null}
              onMaskPainted={onMaskPainted}
              onZoomChange={setZoom}
            />
            {dragOver && <div className="stage__drop">Thả để mở ảnh này</div>}
          </main>
          <AdjustmentsPanel
            schema={schema}
            recipe={recipe}
            onChange={onAdjust}
            onCommit={history.commit}
            onResetAll={resetAll}
            canResetAll={canResetAll}
          />
        </div>
      ) : (
        <main className="stage stage--empty">
          <EmptyState
            profile={profile}
            dragOver={dragOver}
            opening={opening}
            isMock={backend !== null && backend.isMock}
            onOpen={() => void openDialog()}
            onOpenSample={() => void openPath(MOCK_SAMPLE_PATH)}
          />
        </main>
      )}

      {exportOpen && backend && doc && recipe && (
        <ExportDialog backend={backend} info={doc.info} recipe={recipe} onClose={() => setExportOpen(false)} />
      )}
      {settingsOpen && backend && (
        <SettingsDialog
          backend={backend}
          profile={profile}
          ai={ai}
          onReload={reloadSettings}
          uploadAllowed={uploadAllowed}
          onUploadAllowed={changeUploadAllowed}
          onClose={() => setSettingsOpen(false)}
        />
      )}

      <ToastStack toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}
