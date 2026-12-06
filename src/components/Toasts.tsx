import { AlertTriangle, CheckCircle2, Info, X } from "lucide-react";
import type { Toast } from "../hooks/useToasts";

type Props = { toasts: Toast[]; onDismiss: (id: number) => void };

export function ToastStack({ toasts, onDismiss }: Props) {
  return (
    <div className="toasts" aria-live="polite" aria-relevant="additions">
      {toasts.map((t) => (
        <div key={t.id} className={`toast toast--${t.kind}`} role={t.kind === "error" ? "alert" : "status"}>
          <span className="toast__icon" aria-hidden="true">
            {t.kind === "error" ? <AlertTriangle size={16} /> : t.kind === "success" ? <CheckCircle2 size={16} /> : <Info size={16} />}
          </span>
          <p className="toast__text">{t.message}</p>
          <button type="button" className="icon-btn icon-btn--small" aria-label="Đóng thông báo" onClick={() => onDismiss(t.id)}>
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      ))}
    </div>
  );
}
