import { Component, type ErrorInfo, type ReactNode } from "react";

/** Catches a render error so the window shows what failed (and a Reload) instead of going blank. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Paperlike render error:", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div style={{ padding: 24, fontFamily: "system-ui, sans-serif", maxWidth: 720 }}>
        <h2 style={{ marginTop: 0 }}>Paperlike hit an error while drawing the window</h2>
        <p>Reloading usually fixes it. If it happens again, send this text:</p>
        <pre style={{ whiteSpace: "pre-wrap", background: "#f4f1ea", padding: 12, borderRadius: 6 }}>
          {`${error.name}: ${error.message}\n${(error.stack ?? "").split("\n").slice(1, 6).join("\n")}`}
        </pre>
        <button type="button" onClick={() => window.location.reload()}>
          Reload
        </button>
      </div>
    );
  }
}
