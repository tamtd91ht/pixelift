import { useCallback, useEffect, useState } from "react";
import type { Backend } from "../lib/api";
import { errorMessage } from "../lib/format";
import type { ModelProgress, ModelsInfo } from "../lib/types";

const mb = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;

/** Local ONNX models: what is installed, download with progress, cancel and remove. */
export function LocalModels({ backend }: { backend: Backend }) {
  const [info, setInfo] = useState<ModelsInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<Record<string, ModelProgress>>({});
  const [busy, setBusy] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      setInfo(await backend.modelsStatus());
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [backend]);

  useEffect(() => {
    void reload();
    let unlisten: (() => void) | null = null;
    let gone = false;
    void backend
      .onModelProgress((p) => setProgress((cur) => ({ ...cur, [p.id]: p })))
      .then((u) => {
        if (gone) u();
        else unlisten = u;
      });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, [backend, reload]);

  const download = async (id: string) => {
    setError(null);
    setProgress((cur) => ({ ...cur, [id]: { id, done: 0, total: 0 } }));
    try {
      await backend.modelDownload(id);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setProgress((cur) => {
        const next = { ...cur };
        delete next[id];
        return next;
      });
      await reload();
    }
  };

  const remove = async (id: string) => {
    setError(null);
    setBusy(id);
    try {
      await backend.modelRemove(id);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
      await reload();
    }
  };

  return (
    <section className="form-block">
      <h3 className="form-legend">Model trên máy</h3>
      <p className="muted small">
        Dùng cho xoá vật thể, ghép người hoặc vật từ ảnh khác, thay, làm mờ và tách nền. Chạy hoàn toàn trên máy này: ảnh không
        được gửi đi khi chạy model. Tải một lần.
      </p>
      {error && (
        <p className="small" role="alert" style={{ color: "var(--danger)" }}>
          {error}
        </p>
      )}
      {!info ? (
        <p className="muted small">Đang đọc danh sách model…</p>
      ) : (
        <>
          {info.models.map((m) => {
            const p = progress[m.id];
            const pct = p && p.total > 0 ? Math.min(100, (p.done / p.total) * 100) : 0;
            return (
              <div key={m.id} className="model-row">
                <div className="model-row__head">
                  <span className="model-row__name">{m.label}</span>
                  <span className={`status${m.installed ? " status--ok" : ""}`}>
                    {m.installed ? (m.device ? `Đã cài · chạy trên ${m.device}` : "Đã cài") : `Chưa cài · ${mb(m.bytes)}`}
                  </span>
                  {p ? (
                    <button type="button" className="btn btn--small" onClick={() => void backend.modelCancel(m.id)}>
                      Huỷ
                    </button>
                  ) : m.installed ? (
                    <button type="button" className="btn btn--small" disabled={busy !== null} onClick={() => void remove(m.id)}>
                      Gỡ
                    </button>
                  ) : (
                    <button type="button" className="btn btn--small btn--primary" onClick={() => void download(m.id)}>
                      Tải về
                    </button>
                  )}
                </div>
                <p className="muted small">{m.purpose}</p>
                {p && (
                  <>
                    <div className="progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)}>
                      <div className="progress__bar" style={{ width: `${pct}%` }} />
                    </div>
                    <p className="muted small">
                      {p.total > 0 ? `${mb(p.done)} / ${mb(p.total)}` : "Đang kết nối…"}
                    </p>
                  </>
                )}
                <p className="muted small">
                  Giấy phép {m.licence} · nguồn <span className="selectable">{m.source}</span>
                </p>
              </div>
            );
          })}
          {info.gpu_note && <p className="muted small">{info.gpu_note}</p>}
          <p className="muted small">
            Thư mục: <span className="selectable">{info.folder}</span>
          </p>
        </>
      )}
    </section>
  );
}
