import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
// 最先应用外观（浅色 / 深色），第一帧就是对的颜色
import "./lib/theme";
import { App } from "./App";
import { api } from "./lib/api";
import { store } from "./lib/store";
import "./styles.css";
import "./glass.css";
import "./home.css";

// 仅开发模式：方便用 DevTools / 自动化脚本查看会话状态（例如测量音画同步）
if (import.meta.env.DEV) Object.assign(window, { __airhand: { store } });

async function start() {
  // 桌面版：这台电脑的显示偏好记在 config.toml 里（控制台的 WebView 不保存网页数据，见 lib/store.ts），
  // 界面出来之前先读出来；网页版没有这一步（用的是 localStorage）
  try {
    const prefs = await api.consolePrefs?.load();
    if (prefs) store.setPrefs(prefs);
  } catch {
    // 读不到：用默认的
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void start();
