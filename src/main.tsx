import React from "react";
import ReactDOM from "react-dom/client";
import "katex/dist/katex.min.css";
import App from "./App";
import { ErrorBoundary } from "./ErrorBoundary";
import { IS_MAC } from "./platform";
import { installMacMenuBridge } from "./macMenu";
import macStyles from "./mac.css?inline";

// Before the first paint, so text never shows in the fallback font.
if (IS_MAC) {
  installMacMenuBridge();
  const style = document.createElement("style");
  style.dataset.mac = "";
  style.textContent = macStyles;
  document.head.append(style);
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
