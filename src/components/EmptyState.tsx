import { FolderOpen, ImagePlus } from "lucide-react";
import type { RuntimeProfile } from "../lib/types";

type Props = {
  profile: RuntimeProfile | null;
  dragOver: boolean;
  opening: boolean;
  isMock: boolean;
  onOpen: () => void;
  onOpenSample: () => void;
};

export function EmptyState({ profile, dragOver, opening, isMock, onOpen, onOpenSample }: Props) {
  return (
    <div className="empty">
      <button
        type="button"
        className={`dropzone${dragOver ? " dropzone--over" : ""}`}
        onClick={onOpen}
        disabled={opening}
        aria-label="Kéo ảnh vào đây hoặc bấm để mở"
      >
        {opening ? <span className="spinner spinner--large" aria-hidden="true" /> : <ImagePlus size={40} strokeWidth={1.25} aria-hidden="true" />}
        <span className="dropzone__title">{opening ? "Đang mở ảnh…" : "Kéo ảnh vào đây hoặc bấm để mở"}</span>
        <span className="dropzone__hint">JPEG, PNG, WebP, TIFF, BMP</span>
      </button>
      <div className="empty__actions">
        <button type="button" className="btn btn--primary" onClick={onOpen} disabled={opening}>
          <FolderOpen size={15} aria-hidden="true" />
          Mở ảnh…
        </button>
        {isMock && (
          <button type="button" className="btn" onClick={onOpenSample} disabled={opening}>
            Dùng ảnh mẫu
          </button>
        )}
      </div>
      {profile && (
        <p className="empty__tier" title={`${profile.cpu} · ${profile.cores} luồng · ${profile.ram_gb} GB RAM`}>
          <span className="badge">{profile.tier}</span>
          {profile.tier_label}
        </p>
      )}
      {isMock && <p className="empty__mock">Đang chạy bản giả lập trong trình duyệt (không có engine Rust).</p>}
    </div>
  );
}
