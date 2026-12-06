import { useState } from "react";
import type { Backend } from "../lib/api";
import { errorMessage } from "../lib/format";
import type { AiSettings, RuntimeProfile } from "../lib/types";
import { Modal } from "./Modal";

type Props = {
  backend: Backend;
  profile: RuntimeProfile | null;
  ai: AiSettings | null;
  /** Reloads ai_settings and runtime_profile after a change. */
  onReload: () => Promise<void>;
  uploadAllowed: boolean;
  onUploadAllowed: (allowed: boolean) => void;
  onClose: () => void;
};

type KeyRowProps = {
  id: string;
  name: string;
  keySet: boolean;
  busy: boolean;
  onSave: (key: string) => Promise<boolean>;
  onClear: () => Promise<boolean>;
};

function KeyRow({ id, name, keySet, busy, onSave, onClear }: KeyRowProps) {
  const [draft, setDraft] = useState("");
  const inputId = `key-${id}`;
  return (
    <div className="keyrow">
      <div className="form-row">
        <label htmlFor={inputId}>Khoá API</label>
        <span className={`status${keySet ? " status--ok" : ""}`}>{keySet ? "Đã lưu khoá" : "Chưa có khoá"}</span>
      </div>
      <div className="keyrow__controls">
        <input
          id={inputId}
          className="input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={draft}
          placeholder={keySet ? "Nhập khoá mới để thay thế" : `Dán khoá ${name} vào đây`}
          onChange={(e) => setDraft(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && draft.trim() !== "" && !busy) {
              void onSave(draft.trim()).then((ok) => ok && setDraft(""));
            }
          }}
        />
        <button
          type="button"
          className="btn btn--primary"
          disabled={busy || draft.trim() === ""}
          onClick={() => void onSave(draft.trim()).then((ok) => ok && setDraft(""))}
        >
          Lưu
        </button>
        <button type="button" className="btn" disabled={busy || !keySet} onClick={() => void onClear()}>
          Xoá
        </button>
      </div>
    </div>
  );
}

export function SettingsDialog({ backend, profile, ai, onReload, uploadAllowed, onUploadAllowed, onClose }: Props) {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  // Drafts start from the stored values; they are only written by "Lưu lựa chọn model".
  const [selected, setSelected] = useState<string | null>(null);
  const [models, setModels] = useState<Record<string, string>>({});

  const selectedId = selected ?? ai?.image_provider ?? "";
  const modelOf = (id: string, stored: string): string => models[id] ?? stored;
  const dirty =
    !!ai &&
    (selectedId !== ai.image_provider ||
      modelOf("claude", ai.claude.model) !== ai.claude.model ||
      ai.providers.some((p) => modelOf(p.id, p.model) !== p.model));

  /** Runs one backend change, then refreshes the settings; reports success. */
  const act = async (tag: string, okText: string, fn: () => Promise<void>): Promise<boolean> => {
    setBusy(tag);
    setError(null);
    setSaved(null);
    try {
      await fn();
      await onReload();
      setSaved(okText);
      return true;
    } catch (e) {
      setError(errorMessage(e));
      return false;
    } finally {
      setBusy(null);
    }
  };

  const saveOptions = async () => {
    if (!ai) return;
    const all: Record<string, string> = { claude: modelOf("claude", ai.claude.model).trim() };
    for (const p of ai.providers) all[p.id] = modelOf(p.id, p.model).trim();
    const ok = await act("options", "Đã lưu lựa chọn model.", () => backend.setAiOptions(selectedId, all));
    if (ok) {
      setSelected(null);
      setModels({});
    }
  };

  const isBusy = busy !== null;

  return (
    <Modal
      title="Cài đặt"
      wide
      onClose={onClose}
      footer={
        <>
          {/* In the footer so a message never shifts the form under the pointer. */}
          <p className={`modal__status${error ? " modal__status--error" : ""}`} role={error ? "alert" : "status"}>
            {error ?? saved ?? ""}
          </p>
          <button type="button" className="btn" onClick={onClose}>
            Đóng
          </button>
        </>
      }
    >
      <p className="small">
        Claude đọc ảnh và quyết định cách sửa. Việc vẽ thêm, xoá hoặc ghép cần thêm một model sinh ảnh. Khi dùng trợ lý, một
        bản thu nhỏ của ảnh được gửi tới nhà cung cấp tương ứng; ảnh gốc ở độ phân giải đầy đủ không rời khỏi máy. Các khoá
        API được lưu trong Windows Credential Manager, không nằm trong tệp cấu hình của ứng dụng.
      </p>

      <section className="form-block">
        <h3 className="form-legend">Quyền riêng tư</h3>
        <label className="check">
          <input type="checkbox" checked={uploadAllowed} onChange={(e) => onUploadAllowed(e.currentTarget.checked)} />
          <span>Cho phép gửi bản thu nhỏ của ảnh tới dịch vụ AI khi tôi bấm “Thực hiện”</span>
        </label>
        <p className="muted small">Khi tắt, trợ lý bị khoá; “Tự động nâng cấp” và mọi thanh trượt vẫn chạy hoàn toàn trên máy.</p>
      </section>

      {!ai ? (
        <div className="notice">
          <p>Chưa đọc được cấu hình AI.</p>
          <button type="button" className="btn btn--small" disabled={isBusy} onClick={() => void act("reload", "Đã tải lại.", async () => undefined)}>
            Thử lại
          </button>
        </div>
      ) : (
        <>
          <section className="form-block">
            <h3 className="form-legend">Claude (đạo diễn)</h3>
            <p className="muted small">Nhìn ảnh, chẩn đoán và lập kế hoạch chỉnh sửa. Ảnh xem trước được gửi tới Anthropic.</p>
            <KeyRow
              id="claude"
              name="Claude"
              keySet={ai.claude.key_set}
              busy={isBusy}
              onSave={(key) => act("key-claude", "Đã lưu khoá Claude.", () => backend.setProviderKey("claude", key))}
              onClear={() => act("key-claude", "Đã xoá khoá Claude.", () => backend.setProviderKey("claude", ""))}
            />
            <div className="form-row form-row--stack">
              <label htmlFor="model-claude">Model</label>
              <input
                id="model-claude"
                className="input"
                type="text"
                spellCheck={false}
                autoComplete="off"
                value={modelOf("claude", ai.claude.model)}
                placeholder={ai.claude.default_model}
                onChange={(e) => setModels((m) => ({ ...m, claude: e.currentTarget.value }))}
              />
              <p className="muted small">Để trống để dùng mặc định: {ai.claude.default_model}</p>
            </div>
          </section>

          <section className="form-block">
            <h3 className="form-legend">Model sinh ảnh</h3>
            <p className="muted small">Dùng khi yêu cầu cần vẽ lại điểm ảnh: thêm, xoá, ghép, đổi nền. Chọn một nhà cung cấp.</p>
            {ai.providers.length === 0 && <p className="muted small">Bản này chưa có nhà cung cấp model sinh ảnh nào.</p>}
            <div role="radiogroup" aria-label="Nhà cung cấp model sinh ảnh">
              {ai.providers.map((p) => {
                const isSel = selectedId === p.id;
                return (
                  <div key={p.id} className={`provider${isSel ? " is-selected" : ""}`}>
                    <label className="check provider__pick">
                      <input type="radio" name="image-provider" checked={isSel} onChange={() => setSelected(p.id)} />
                      <span className="provider__name">{p.label}</span>
                      {ai.image_provider === p.id && <span className="tag">Đang dùng</span>}
                    </label>
                    {p.note && <p className="muted small">{p.note}</p>}
                    <KeyRow
                      id={p.id}
                      name={p.label}
                      keySet={p.key_set}
                      busy={isBusy}
                      onSave={(key) => act(`key-${p.id}`, `Đã lưu khoá ${p.label}.`, () => backend.setProviderKey(p.id, key))}
                      onClear={() => act(`key-${p.id}`, `Đã xoá khoá ${p.label}.`, () => backend.setProviderKey(p.id, ""))}
                    />
                    <div className="form-row form-row--stack">
                      <label htmlFor={`model-${p.id}`}>Model</label>
                      <input
                        id={`model-${p.id}`}
                        className="input"
                        type="text"
                        spellCheck={false}
                        autoComplete="off"
                        value={modelOf(p.id, p.model)}
                        placeholder={p.default_model}
                        onChange={(e) => setModels((m) => ({ ...m, [p.id]: e.currentTarget.value }))}
                      />
                    </div>
                    {p.key_url && (
                      <p className="small">
                        <span className="muted">Lấy khoá tại: </span>
                        <span className="selectable">{p.key_url}</span>
                      </p>
                    )}
                  </div>
                );
              })}
            </div>
            <div className="form-row form-row--end">
              {dirty && <span className="muted small">Có thay đổi chưa lưu</span>}
              <button type="button" className="btn btn--primary" disabled={!dirty || isBusy} onClick={() => void saveOptions()}>
                Lưu lựa chọn model
              </button>
            </div>
          </section>
        </>
      )}

      <section className="form-block">
        <h3 className="form-legend">Về máy này</h3>
        {profile ? (
          <dl className="facts facts--wide">
            <dt>Cấp máy</dt>
            <dd>
              <span className="badge">{profile.tier}</span> {profile.tier_label}
            </dd>
            <dt>GPU</dt>
            <dd>
              {profile.gpus.length === 0
                ? "Không phát hiện GPU rời"
                : profile.gpus.map((g, i) => (
                    <div key={i}>
                      {g.name}
                      {g.vram_mb > 0 ? ` · ${(g.vram_mb / 1024).toFixed(1).replace(".", ",")} GB VRAM` : ""}
                    </div>
                  ))}
            </dd>
            {profile.adapters.length > 0 && (
              <>
                <dt>Bộ tăng tốc</dt>
                <dd>{profile.adapters.join(", ")}</dd>
              </>
            )}
            <dt>CPU</dt>
            <dd>
              {profile.cpu} · {profile.cores} luồng
            </dd>
            <dt>RAM</dt>
            <dd>{Math.round(profile.ram_gb * 10) / 10} GB</dd>
            <dt>Phiên bản</dt>
            <dd>Pixelift {profile.version}</dd>
          </dl>
        ) : (
          <p className="muted small">Chưa đọc được thông tin máy.</p>
        )}
      </section>
    </Modal>
  );
}
