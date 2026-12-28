import { useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { useAppStore } from "../../store/appStore";
import { Tooltip } from "../ui/Tooltip";
import { ModelSelect } from "../models/ModelSelect";
import { MEMORY_ACCESS_LEVELS } from "../../constants/agents";
import { isTauri } from "../../api/browserFallback";
import { STARTER_ID, STARTER_REPO, useModels } from "../../hooks/useModels";
import { api, isAndroid } from "../../api/tauri";
import { Icon } from "../ui/Icon";
import { SkillPicker } from "../skills/SkillPicker";


export function ChatSettingsPanel({ chatId }: { chatId: string }) {
  const { t, i18n } = useTranslation();
  const chat = useAppStore((s) => s.chats.find((c) => c.id === chatId));
  const settings = useAppStore((s) => s.settings);
  const updateChat = useAppStore((s) => s.updateChat);
  const { models, refresh, loading: modelsLoading, progress } = useModels();
  const [downloading, setDownloading] = useState(false);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const lang = i18n.language === "ru" ? "ru" : "en";

  if (!chat) return null;

  const groups = settings?.agentGroups ?? [];
  const teamMode = Boolean(chat.agentGroupId);
  const starter = models.find((m) => m.id === STARTER_ID);
  const starterNeedsDownload = Boolean(!teamMode && chat.modelId === STARTER_ID && starter && !starter.path);

  const toggle = (key: keyof typeof chat.permissions) => {
    updateChat(chatId, { permissions: { ...chat.permissions, [key]: !chat.permissions[key] } });
  };

  const setMode = (mode: "single" | "team") => {
    if (mode === "single") {
      updateChat(chatId, {
        agentGroupId: undefined,
        workspacePath: undefined,
        modelId: chat.modelId === "default" ? STARTER_ID : chat.modelId,
      });
    } else if (groups.length > 0) {
      updateChat(chatId, { agentGroupId: chat.agentGroupId ?? groups[0].id });
    }
  };

  const downloadStarter = async () => {
    setDownloading(true);
    setDownloadError(null);
    try {
      await api.downloadStarterModel();
      await refresh();
      updateChat(chatId, { modelId: STARTER_ID });
    } catch (e) {
      setDownloadError(String(e));
    } finally {
      setDownloading(false);
    }
  };

  return (
    <div className="chat-settings-panel">
      <div className="form-row">
        <label className="form-label">{t("chat.chatTitle")}</label>
        <input className="m3-input" value={chat.title} onChange={(e) => updateChat(chatId, { title: e.target.value })} />
      </div>

      <div className="form-row">
        <label className="form-label">{t("chat.responseMode")}</label>
        <div className="segmented" role="group" aria-label={t("chat.responseMode")}>
          <button
            type="button"
            className={!teamMode ? "active" : ""}
            onClick={() => setMode("single")}
          >
            {t("chat.modeSingle")}
          </button>
          <button
            type="button"
            className={teamMode ? "active" : ""}
            onClick={() => setMode("team")}
            disabled={groups.length === 0}
            title={groups.length === 0 ? t("chat.modeTeamDisabled") : undefined}
          >
            {t("chat.modeTeam")}
          </button>
        </div>
        <p className="field-hint">
          {teamMode ? t("chat.teamModelHint") : t("chat.singleModelHint")}
        </p>
      </div>

      {!teamMode && (
        <>
          <ModelSelect
            label={t("models.select")}
            value={chat.modelId === "default" ? STARTER_ID : chat.modelId}
            onChange={(modelId) => updateChat(chatId, { modelId })}
          />
          {(chat.modelId === STARTER_ID || chat.modelId === "default") && (
            <p className="field-hint">{t("chat.starterLimitHint")}</p>
          )}
          {starterNeedsDownload && isTauri() && (
            <div className="form-row starter-download-row">
              <p className="field-hint">{t("chat.starterDownloadHint")}</p>
              <button
                type="button"
                className="m3-filled-btn"
                disabled={downloading || modelsLoading}
                onClick={downloadStarter}
              >
                {downloading ? `${t("models.downloading")} ${Math.round((progress[STARTER_REPO] ?? 0) * 100)}%` : t("chat.starterDownloadBtn")}
              </button>
              {downloadError && <p className="field-error">{downloadError}</p>}
            </div>
          )}
        </>
      )}

      {teamMode && groups.length > 0 && (
        <div className="form-row">
          <label className="form-label">{t("chat.agentGroup")}</label>
          <select
            className="m3-input"
            value={chat.agentGroupId ?? ""}
            onChange={(e) => updateChat(chatId, { agentGroupId: e.target.value || undefined })}
          >
            {groups.map((g) => (
              <option key={g.id} value={g.id}>
                {g.name}
              </option>
            ))}
          </select>
        </div>
      )}

      <div className="form-row">
        <label className="form-label">{t("chat.systemPrompt")}</label>
        <textarea
          className="m3-input scroll-y"
          rows={2}
          value={chat.systemPrompt}
          onChange={(e) => updateChat(chatId, { systemPrompt: e.target.value })}
          placeholder={t("chat.systemPromptPh")}
        />
      </div>

      <SkillPicker value={chat.skills ?? []} onChange={(skills) => updateChat(chatId, { skills })}
        hint={teamMode ? t("skills.teamHint") : undefined} />

      {!teamMode && (
      <>
      <div className="form-row">
        <label className="form-label">{t("chat.genPreset")}</label>
        <div className="segmented" role="group">
          {(
            [
              ["creative", 1.0],
              ["balanced", 0.7],
              ["precise", 0.3],
              ["code", 0.15],
            ] as const
          ).map(([key, temp]) => (
            <button
              key={key}
              type="button"
              className={Math.abs(chat.temperature - temp) < 0.05 ? "active" : ""}
              onClick={() => updateChat(chatId, { temperature: temp })}
            >
              {t(`chat.preset${key.charAt(0).toUpperCase()}${key.slice(1)}` as "chat.presetCreative")}
            </button>
          ))}
        </div>
      </div>
      <div className="chat-settings-grid">
        <div>
          <label className="form-label">{t("chat.temperature")}</label>
          <input
            type="number"
            step={0.1}
            min={0}
            max={2}
            className="m3-input"
            value={chat.temperature}
            onChange={(e) => updateChat(chatId, { temperature: Math.min(2, Math.max(0, Number(e.target.value) || 0)) })}
          />
        </div>
        <div>
          <label className="form-label" title={t("chat.maxTokensReplyHint")}>{t("chat.maxTokensReply")}</label>
          <input
            type="number"
            min={64}
            max={8192}
            step={64}
            className="m3-input"
            value={chat.maxTokens}
            onChange={(e) =>
              updateChat(chatId, { maxTokens: Math.min(8192, Math.max(16, Number(e.target.value) || 512)) })
            }
          />
        </div>
        <div>
          <label className="form-label">{t("chat.ramLimit")}</label>
          <input
            type="number"
            className="m3-input"
            value={chat.ramLimitMb}
            onChange={(e) => updateChat(chatId, { ramLimitMb: Math.max(1024, Number(e.target.value) || 8192) })}
          />
        </div>
      </div>
      </>
      )}

      {teamMode && (
        <p className="field-hint form-row">{t("chat.teamParamsHint")}</p>
      )}

      {teamMode && chat.agentGroupId && isTauri() && (
        <div className="form-row">
          <label className="form-label">{t("chat.workspaceFolder")}</label>
          <p className="field-hint">{t("chat.workspaceHint")}</p>
          <div className="workspace-picker">
            <input
              className="m3-input mono"
              readOnly
              value={chat.workspacePath ?? ""}
              placeholder={t("chat.workspacePh")}
            />
            <button
              type="button"
              className="m3-tonal-btn"
              disabled={isAndroid()}
              onClick={async () => {
                const selected = await open({ directory: true, multiple: false });
                if (typeof selected === "string") {
                  updateChat(chatId, { workspacePath: selected });
                }
              }}
            >
              {t("chat.workspacePick")}
            </button>
            {chat.workspacePath && (
              <button
                type="button"
                className="icon-btn"
                aria-label={t("chat.workspaceClear")}
                onClick={() => updateChat(chatId, { workspacePath: undefined })}
              >
                <Icon name="close" />
              </button>
            )}
          </div>
        </div>
      )}

      <div className="form-row">
        <label className="form-label">{t("memory.accessLevel")}</label>
        <select
          className="m3-input"
          value={chat.memoryAccess}
          onChange={(e) => updateChat(chatId, { memoryAccess: e.target.value })}
        >
          {MEMORY_ACCESS_LEVELS.map((l) => (
            <option key={l.id} value={l.id}>
              {l[lang]}
            </option>
          ))}
        </select>
      </div>

      <div className="form-row">
        <label className="form-label">{t("chat.permsTitle")}</label>
        <div className="chips">
          {(["internet", "stm", "ltm", "camera", "microphone", "screen", "files", "tools"] as const).map((k) => (
            <Tooltip key={k} text={t(`chat.permTip.${k}`)}>
              <button
                type="button"
                className={`m3-chip ${chat.permissions[k] ? "active" : ""}`}
                onClick={() => toggle(k)}
              >
                {t(`chat.perm.${k}`)}
              </button>
            </Tooltip>
          ))}
        </div>
        {chat.permissions.internet && <p className="field-hint">{t("chat.internetSearchHint")}</p>}
      </div>
    </div>
  );
}
