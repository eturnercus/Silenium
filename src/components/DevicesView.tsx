import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, CaptureResult, DeviceStatus } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { Icon } from "./ui/Icon";
import { AgentBrowser } from "./devices/AgentBrowser";
import "../styles/agent-browser.css";

export function DevicesView() {
  const { t } = useTranslation();
  const [status, setStatus] = useState<DeviceStatus | null>(null);
  const [lastCapture, setLastCapture] = useState<CaptureResult | null>(null);
  const [busy, setBusy] = useState(false);
  const devices = useAppStore((s) => s.settings?.devices);

  useEffect(() => {
    api.getDeviceStatus().then(setStatus).catch(() => {});
  }, []);

  const runCapture = async (type: "screen" | "audio" | "camera" | "ocr" | "stt") => {
    setBusy(true);
    try {
      const run = {
        screen: () => api.captureScreen(false),
        ocr: () => api.captureScreen(true),
        audio: () => api.captureAudio(false),
        stt: () => api.captureAudio(true),
        camera: api.captureCamera,
      }[type];
      setLastCapture(await run());
    } catch (e) {
      setLastCapture({ success: false, message: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page">
      {status && (
        <div className="device-list">
          <StatusCard label={t("devices.camera")} active={status.cameraAvailable} off={!devices?.cameraEnabled} />
          <StatusCard label={t("devices.microphone")} active={status.microphoneAvailable} off={!devices?.microphoneEnabled} />
          <StatusCard label={t("devices.screen")} active={status.screenCaptureAvailable} off={!devices?.screenCaptureEnabled} />
          <StatusCard label={t("devices.ocr")} active={status.ocrAvailable} off={!devices?.ocrOnImages} />
          <StatusCard label={t("devices.transcribe")} active={status.sttAvailable} off={!devices?.transcribeAudio} />
        </div>
      )}
      <div className="row">
        <button className="btn btn-secondary" disabled={busy || !devices?.screenCaptureEnabled} onClick={() => runCapture("screen")}>
          <Icon name="devices" />{t("devices.screen")}
        </button>
        <button className="btn btn-secondary" disabled={busy || !devices?.screenCaptureEnabled} onClick={() => runCapture("ocr")}>
          <Icon name="text" />{t("devices.capture.ocr")}
        </button>
        {status?.nativeMedia && (<>
        <button className="btn btn-secondary" disabled={busy} onClick={() => runCapture("audio")}>
          <Icon name="mic" />{t("devices.microphone")}
        </button>
        <button className="btn btn-secondary" disabled={busy} onClick={() => runCapture("stt")}>
          <Icon name="text" />{t("devices.capture.stt")}
        </button>
        <button className="btn btn-secondary" disabled={busy} onClick={() => runCapture("camera")}>
          <Icon name="camera" />{t("devices.camera")}
        </button>
        </>)}
      </div>

      {status && !status.nativeMedia && <p className="field-hint">{t("devices.useChatButtons")}</p>}

      {lastCapture && (
        <div className={`card capture-result${lastCapture.success ? "" : " capture-error"}`}>
          <p>{lastCapture.message}</p>
          {lastCapture.dataBase64 && lastCapture.mimeType?.startsWith("image/") && (
            <img
              className="capture-preview"
              src={`data:${lastCapture.mimeType};base64,${lastCapture.dataBase64}`}
              alt={t("devices.capture.preview")}
            />
          )}
          {lastCapture.dataBase64 && lastCapture.mimeType?.startsWith("audio/") && (
            <audio controls src={`data:${lastCapture.mimeType};base64,${lastCapture.dataBase64}`} />
          )}
          {lastCapture.text && (
            <pre className="capture-text scroll-y">{lastCapture.text}</pre>
          )}
        </div>
      )}

      <AgentBrowser />

    </div>
  );
}

function StatusCard({ label, active, off }: { label: string; active: boolean; off?: boolean }) {
  const { t } = useTranslation();
  return (
      <div className="device-status">
        <span>{label}</span>
        <span className={`badge ${off ? "" : active ? "badge-green" : "badge-red"}`}>
          {t(off ? "devices.statusDisabled" : active ? "devices.statusOn" : "devices.statusOff")}
        </span>
      </div>
  );
}
