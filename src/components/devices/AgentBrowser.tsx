import { SyntheticEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../../api/tauri";
import { useDesktopAgent } from "../../hooks/useDesktopAgent";
import { useAppStore } from "../../store/appStore";

export function AgentBrowser() {
  const { t } = useTranslation();
  const state = useDesktopAgent();
  const settings = useAppStore((s) => s.settings);
  const [urlInput, setUrlInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const enabled =
    (settings?.devices?.desktopControlEnabled as boolean) &&
    (settings?.devices?.browserAutomationEnabled as boolean);

  const browser = state?.browser;
  const mouse = state?.virtualMouse;
  const liveOn = state?.webview.liveEnabled ?? false;

  // Скрипты на странице запрещены, поэтому нажатия на ссылки ловит само окно программы.
  const onFrameLoad = (e: SyntheticEvent<HTMLIFrameElement>) => {
    e.currentTarget.contentDocument?.addEventListener("click", (event) => {
      const link = (event.target as Element | null)?.closest?.("a");
      if (!link) return;
      event.preventDefault();
      if (/^https?:/.test(link.href)) void navigate(link.href);
    });
  };

  const navigate = async (url: string) => {
    setBusy(true);
    setError("");
    try {
      await api.browserNavigateInApp(url);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const search = async () => {
    const q = urlInput.trim();
    if (!q) return;
    setBusy(true);
    setError("");
    try {
      await api.browserSearchInApp(q);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const toggleLive = async () => {
    setBusy(true);
    setError("");
    try {
      await api.setAgentWebviewLive(!liveOn);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!enabled) {
    return (
      <div className="agent-browser card">
        <h3>{t("devices.agentBrowser.title")}</h3>
        <p className="field-hint">{t("devices.agentBrowser.disabledHint")}</p>
      </div>
    );
  }

  return (
    <div className="agent-browser card">
      <div className="agent-browser-head">
        <div>
          <h3>{t("devices.agentBrowser.title")}</h3>
          <p className="field-hint">{t("devices.agentBrowser.dualMouseHint")}</p>
        </div>
          <span className={`badge ${liveOn ? "badge-green" : "badge-blue"}`}>
            {liveOn ? t("devices.agentBrowser.liveOn") : t("devices.agentBrowser.liveOff")}
          </span>
      </div>

      <div className="agent-browser-bar">
        <input
          className="m3-input"
          value={urlInput}
          onChange={(e) => setUrlInput(e.target.value)}
          placeholder={t("devices.agentBrowser.urlPh")}
          onKeyDown={(e) => e.key === "Enter" && (/^\S+\.\S+$/.test(urlInput.trim()) ? navigate(urlInput) : search())}
        />
        <button type="button" className="m3-tonal-btn" disabled={busy || !urlInput.trim()} onClick={() => navigate(urlInput)}>
          {t("devices.agentBrowser.go")}
        </button>
        <button type="button" className="m3-tonal-btn" disabled={busy} onClick={search}>
          {t("devices.agentBrowser.search")}
        </button>
        <button type="button" className={`m3-tonal-btn${liveOn ? " active" : ""}`} disabled={busy} onClick={toggleLive}>
          {liveOn ? t("devices.agentBrowser.liveDisable") : t("devices.agentBrowser.liveEnable")}
        </button>
        {liveOn && (
          <button type="button" className="m3-tonal-btn" disabled={busy} onClick={() => api.showAgentWebview().catch((e) => setError(String(e)))}>
            {t("devices.agentBrowser.showWindow")}
          </button>
        )}
      </div>


      {(error || browser?.status === "error") && <div className="agent-browser-error">{error || browser?.message}</div>}

      <div className="agent-browser-frame-wrap">
        <div className="agent-browser-status">
          <span className="mono">{browser?.url || "—"}</span>
          <span className={`badge ${browser?.status === "ready" ? "badge-green" : browser?.status === "error" ? "badge-red" : "badge-blue"}`}>
            {t(`devices.agentBrowser.status.${browser?.status ?? "idle"}`, browser?.status ?? "idle")}
          </span>
        </div>
        <p className="field-hint">{liveOn ? t("devices.agentBrowser.liveHint") : t("devices.agentBrowser.previewHint")}</p>
        <div className="agent-browser-viewport">
          {browser?.htmlSrcdoc ? (
            <iframe
              title="agent-browser"
              className="agent-browser-iframe"
              sandbox="allow-same-origin"
              srcDoc={browser.htmlSrcdoc}
              onLoad={onFrameLoad}
            />
          ) : (
            <div className="agent-browser-placeholder">{t("devices.agentBrowser.empty")}</div>
          )}
          {mouse?.visible && (
            <div
              className={`agent-virtual-cursor${mouse.clicking ? " clicking" : ""}`}
              style={{ left: `${mouse.x * 100}%`, top: `${mouse.y * 100}%` }}
              title={mouse.label || t("devices.agentBrowser.aiCursor")}
            >
              <span className="agent-cursor-icon" />
              {mouse.label && <span className="agent-cursor-label">{mouse.label}</span>}
            </div>
          )}
        </div>
        {browser?.links && browser.links.length > 0 && (
          <div className="agent-browser-links scroll-y">
            <div className="label">{t("devices.agentBrowser.links")}</div>
            {browser.links.slice(0, 12).map((link) => (
              <button
                key={link.index}
                type="button"
                className="agent-link-btn"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  setError("");
                  try {
                    await api.browserClickInApp(link.index);
                  } catch (e) {
                    setError(String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                <span>{link.text || link.href}</span>
                <span className="mono">{link.href.slice(0, 48)}</span>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
