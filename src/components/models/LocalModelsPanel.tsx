import { useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { api, isAndroid, ModelInfo } from "../../api/tauri";
import { STARTER_ID, STARTER_REPO, useModels } from "../../hooks/useModels";
import { Icon } from "../ui/Icon";
import { isTauri } from "../../api/browserFallback";


export function LocalModelsPanel() {
  const { t } = useTranslation();
  const { models, modelsDir, refresh, loading, progress } = useModels();
  const [msg, setMsg] = useState("");
  const [starterDl, setStarterDl] = useState(false);
  const starter = models.find((m) => m.id === STARTER_ID);
  const starterReady = Boolean(starter?.path && starter.loaded);
  const local = models.filter((m) => m.path);

  const browseFile = async () => {
    const selected = await open({
      multiple: false,
      filters: [{
        name: "GGUF",
        extensions: ["gguf"],
      }],
    });
    if (!selected || typeof selected !== "string") return;
    try {
      const model = await api.loadModel(selected);
      setMsg(t("models.loadedOk", { name: model.name }));
      refresh();
    } catch (e) {
      setMsg(String(e));
    }
  };

  const scanFolder = async () => {
    const found = await api.scanLocalModels();
    setMsg(t("models.scanResult", { count: found.length }));
    refresh();
  };

  const verify = async (m: ModelInfo) => {
    setMsg(t("models.verifying", { name: m.name }));
    const ok = await api.verifyModel(m.id).catch(() => false);
    setMsg(t(ok ? "models.verifyOk" : "models.verifyFail", { name: m.name }));
  };

  const copyPath = async () => {
    try {
      await navigator.clipboard.writeText(modelsDir);
      setMsg(t("models.pathCopied"));
    } catch {
      setMsg(modelsDir);
    }
  };

  const fmtSize = (b?: number) => (b ? `${(b / 1048576).toFixed(1)} MB` : "—");

  const downloadStarter = async () => {
    setStarterDl(true);
    setMsg(t("models.downloading"));
    try {
      const result = await api.downloadStarterModel();
      setMsg(result.message);
      await refresh();
    } catch (e) {
      setMsg(String(e));
    }
    setStarterDl(false);
  };

  return (
    <div className="models-local scroll-y">
      {isTauri() && (
        <div className="m3-card starter-model-card">
          <h3>{t("models.starterTitle")}</h3>
          <p className="form-hint">{t("chat.starterDownloadHint")}</p>
          <div className="model-card-main">
            {starterReady && <Icon name="check" />}
            <strong>{starter?.name ?? "Silenium Starter"}</strong>
            {starter?.sizeBytes ? (
              <span className="form-hint">{(starter.sizeBytes / 1048576).toFixed(0)} MB</span>
            ) : null}
          </div>
          <button
            type="button"
            className={starterReady ? "m3-outlined-btn" : "m3-filled-btn"}
            disabled={starterDl}
            onClick={downloadStarter}
          >
            {starterDl
              ? `${t("models.downloading")} ${Math.round((progress[STARTER_REPO] ?? 0) * 100)}%`
              : starterReady
                ? t("models.starterRedownload")
                : t("chat.starterDownloadBtn")}
          </button>
        </div>
      )}
      <div className="m3-card models-dir-card">
        <h3>{t("models.localTitle")}</h3>
        <p className="form-hint">{t("models.localDesc")}</p>
        <div className="models-dir-path mono">{modelsDir}</div>
        <p className="form-hint">{t("models.localHint")}</p>
        <div className="models-actions">
          {!isAndroid() && <button type="button" className="m3-filled-btn" onClick={browseFile}>{t("models.browse")}</button>}
          <button type="button" className="m3-outlined-btn" onClick={scanFolder} disabled={loading}>{t("models.scan")}</button>
          <button type="button" className="m3-tonal-btn" onClick={copyPath}>{t("models.copyPath")}</button>
        </div>
        {msg && <p className="models-msg">{msg}</p>}
      </div>

      <h4 className="models-section-title">{t("models.loadedTab")} ({local.length})</h4>
      {local.length === 0 ? (
        <p className="form-hint">{t("models.noneLocal")}</p>
      ) : local.map((m) => (
        <div key={m.id} className="m3-card model-card">
          <div className="model-card-main">
            <strong>{m.name}</strong>
            <span className="m3-chip">{m.format}</span>
            <span className="m3-chip">{m.source}</span>
            {m.verified && <span className="badge badge-green">{t("models.verified")}</span>}
          </div>
          <div className="model-card-meta mono">{m.path || "—"}</div>
          <div className="model-card-meta">{fmtSize(m.sizeBytes)}</div>
          <button type="button" className="m3-outlined-btn sm" onClick={() => verify(m)}>
            {t("models.verify")}
          </button>
        </div>
      ))}
    </div>
  );
}
