import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles/tokens.css";

interface ErrorBoundaryState {
  error: Error | null;
}

class AppErrorBoundary extends React.Component<
  { children: React.ReactNode },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="flex h-screen flex-col items-center justify-center gap-3 bg-[#0F141C] p-6 text-center text-xs text-[#E6EAF2]">
          <p className="text-sm font-semibold text-[#F5A623]">
            Terjadi kesalahan saat merender UI
          </p>
          <pre className="max-w-xl overflow-auto rounded border border-[#2C3545] bg-[#141A24] p-3 text-left text-[11px] text-[#FF8A8A]">
            {this.state.error.message}
          </pre>
          <button
            type="button"
            onClick={() => window.location.reload()}
            className="rounded bg-[#F5A623] px-3 py-1.5 font-semibold text-[#141820]"
          >
            Muat Ulang
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <AppErrorBoundary>
      <App />
    </AppErrorBoundary>
  </React.StrictMode>,
);
