import { Component, type ErrorInfo, type ReactNode } from "react";

type Props = { children: ReactNode };
type State = { error: Error | null };

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: unknown): State {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error("Pixelift UI error:", error, info.componentStack);
  }

  render(): ReactNode {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="crash" role="alert">
        <h1>Giao diện gặp lỗi</h1>
        <p>Ảnh gốc của bạn không bị ảnh hưởng. Bạn có thể thử tải lại giao diện.</p>
        <pre className="crash__detail">{error.message}</pre>
        <div className="crash__actions">
          <button type="button" className="btn" onClick={() => this.setState({ error: null })}>
            Thử tiếp tục
          </button>
          <button type="button" className="btn btn--primary" onClick={() => window.location.reload()}>
            Tải lại giao diện
          </button>
        </div>
      </div>
    );
  }
}
