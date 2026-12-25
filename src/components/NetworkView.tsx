import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, NetworkLog } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { PageIntro } from "./ui/PageIntro";
import { EmptyState } from "./ui/EmptyState";
import { isTauri } from "../api/browserFallback";

export function NetworkView() {
  const { t } = useTranslation();
  const [logs, setLogs] = useState<NetworkLog[]>([]);
  const [audit, setAudit] = useState<string[]>([]);
  const [tab, setTab] = useState<"http" | "audit">("http");
  const [searchQ, setSearchQ] = useState("");
  const [searching, setSearching] = useState(false);
  const [result, setResult] = useState("");

  const chats = useAppStore((s) => s.chats);
  const groups = useAppStore((s) => s.settings?.agentGroups);

  /** Кто отправил запрос: агент, чат или никто из них. */
  const who = (log: NetworkLog) => {
    const agent = groups?.flatMap((g) => g.members).find((m) => m.id === log.agentId);
    const chat = chats.find((c) => c.id === log.chatId);
    return [agent?.name ?? log.agentId, chat?.title].filter(Boolean).join(", ");
  };

  const refresh = () => {
    if (!isTauri()) return;
    api.getNetworkLogs().then(setLogs).catch(() => {});
    api.getAuditLogs(150).then(setAudit).catch(() => {});
  };

  useEffect(() => {
    refresh();
    const iv = setInterval(refresh, 3000);
    return () => clearInterval(iv);
  }, []);

  const ddgSearch = async () => {
    if (!searchQ.trim()) return;
    setSearching(true);
    try {
      setResult(await api.webSearch(searchQ));
    } catch (e) {
      setResult(String(e));
    }
    refresh();
    setSearching(false);
  };

  return (
    <div className="page">
      <PageIntro description={t("network.pageIntro")} />
      <div className="form-row">
        <label className="form-label" htmlFor="net-search">{t("network.ddgSearch")}</label>
        <div className="row">
          <input id="net-search" className="grow" value={searchQ} onChange={(e) => setSearchQ(e.target.value)}
            placeholder={t("network.ddgPlaceholder")} onKeyDown={(e) => e.key === "Enter" && ddgSearch()} />
          <button type="button" className="m3-filled-btn" onClick={ddgSearch} disabled={searching || !searchQ.trim()}>
            {t(searching ? "network.searching" : "network.find")}
          </button>
        </div>
        <p className="field-hint">{t("network.ddgDesc")}</p>
        {result && <pre className="capture-text">{result}</pre>}
      </div>

      <div className="m3-tabs">
        <button type="button" className={`m3-tab ${tab === "http" ? "active" : ""}`} onClick={() => setTab("http")}>{t("network.requests")}</button>
        <button type="button" className={`m3-tab ${tab === "audit" ? "active" : ""}`} onClick={() => setTab("audit")}>{t("network.audit")}</button>
      </div>
      {tab === "http" && logs.length === 0 && (
        <EmptyState icon="network" title={t("network.noLogsTitle")} description={t("network.noLogs")} />
      )}
      {tab === "http" && logs.map((log) => (
        <div key={log.id} className="log-row">
          <span className="log-time">{new Date(log.timestamp).toLocaleTimeString()}</span>
          <div className="grow">
            <div className="log-url">{log.url}</div>
            <div className="log-meta">
              {[who(log), log.method, log.status, `${log.durationMs} ${t("network.ms")}`].filter(Boolean).join(", ")}
            </div>
            {log.blockReason && <div className="field-error">{log.blockReason}</div>}
            {log.responsePreview && <pre>{log.responsePreview}</pre>}
          </div>
          <span className={`badge ${log.blocked ? "badge-red" : "badge-green"}`} style={{ alignSelf: "flex-start" }}>
            {t(log.blocked ? "network.blocked" : "network.allowed")}
          </span>
        </div>
      ))}
      {tab === "audit" && audit.length === 0 && (
        <EmptyState icon="network" title={t("network.noAuditTitle")} description={t("network.noAudit")} />
      )}
      {tab === "audit" && audit.map((line, i) => (
        <div key={i} className="log-row"><span className="grow">{line}</span></div>
      ))}
    </div>
  );
}
