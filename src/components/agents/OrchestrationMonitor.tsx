import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../store/appStore";
import { api } from "../../api/tauri";
import { AGENT_ROLES, ORCHESTRATION_STRATEGIES } from "../../constants/agents";
import { useModels } from "../../hooks/useModels";

export function OrchestrationMonitor() {
  const { t, i18n } = useTranslation();
  const lang = i18n.language === "ru" ? "ru" : "en";
  const { models } = useModels();
  const { monitorEvents, clearMonitor, activeAgentTask } = useAppStore();

  // На схеме последняя задача, в журнале — все.
  const taskId = activeAgentTask?.taskId ?? monitorEvents.find((e) => e.taskId)?.taskId;
  const events = useMemo(() => monitorEvents.filter((e) => e.taskId === taskId).reverse(), [monitorEvents, taskId]);
  const rounds = useMemo(() => {
    const map = new Map<number, typeof events>();
    for (const e of events) {
      if (e.type === "round_start") continue;
      const r = e.round ?? 0;
      map.set(r, [...(map.get(r) ?? []), e]);
    }
    return [...map.entries()].sort((a, b) => a[0] - b[0]);
  }, [events]);

  const phase = (type: string) => t(`agents.phase.${type}`, { defaultValue: type });
  const modelName = (id: string) => models.find((m) => m.id === id)?.name ?? id;
  // При старте агент сообщает только идентификатор роли.
  const message = (e: (typeof monitorEvents)[number]) =>
    e.type === "agent_start" ? AGENT_ROLES.find((r) => r.id === e.message)?.[lang] ?? e.message : e.message;
  const mode = events.find((e) => e.orchestrationMode)?.orchestrationMode;

  return (
    <div className="orch-monitor">
      <div className="orch-monitor-head">
        <div className="row">
          <h3>{t("agents.monitorTitle")}</h3>
          {mode && <span className="badge">{ORCHESTRATION_STRATEGIES.find((s) => s.id === mode)?.[lang] ?? mode}</span>}
          {activeAgentTask && <span className="badge badge-live">{t("agents.monitorLive")}: {activeAgentTask.groupName}</span>}
        </div>
        <div className="row">
          {activeAgentTask && (
            <button type="button" className="m3-outlined-btn danger" onClick={() => void api.stopAgentTeam(activeAgentTask.taskId).catch(() => {})}>
              {t("agents.stopTeam")}
            </button>
          )}
          <button type="button" className="m3-outlined-btn" onClick={clearMonitor} disabled={monitorEvents.length === 0}>
            {t("agents.clearMonitor")}
          </button>
        </div>
      </div>

      {monitorEvents.length === 0 && <p className="page-intro-desc">{t("agents.noEvents")}</p>}

      {rounds.length > 0 && (
        <div className="orch-flow">
          {rounds.map(([round, list]) => (
            <div key={round} className="orch-round-col">
              <div className="orch-round-title">
                {round === 0 ? t("agents.monitorTask") : `${t("agents.monitorRound")} ${round}`}
              </div>
              <div className="orch-round-lane">
                {list
                  // Начало работы агента видно, только пока нет его ответа.
                  .filter((e, i) => e.type !== "agent_start" || !list.slice(i + 1).some((x) => x.agentId === e.agentId && ["agent", "agent_done"].includes(x.type)))
                  .map((e) => (
                    <div key={e.id} className={`orch-node ${e.status}`}>
                      <div className="orch-node-head">
                        {e.agentName && <strong>{e.agentName}</strong>}
                        <span className="orch-phase">{phase(e.type)}</span>
                        {e.modelId && e.modelId !== "default" && <span className="orch-model">{modelName(e.modelId)}</span>}
                      </div>
                      <div className="orch-node-body">{message(e)}</div>
                      {e.status === "running" && e.agentId && activeAgentTask && (
                        <button type="button" className="m3-outlined-btn sm danger"
                          onClick={() => void api.stopAgentMember(activeAgentTask.taskId, e.agentId!).catch(() => {})}>
                          {t("agents.stopAgent")}
                        </button>
                      )}
                    </div>
                  ))}
              </div>
            </div>
          ))}
        </div>
      )}

      {monitorEvents.length > 0 && (
        <details className="log">
          <summary>{t("agents.log")}</summary>
          {monitorEvents.map((e) => (
            <div key={e.id} className={`log-row ${e.status === "error" ? "error" : ""}`}>
              <span className="log-time">{new Date(e.timestamp).toLocaleTimeString()}</span>
              <div className="grow">
                {e.agentName && <strong>{e.agentName} </strong>}
                <span className="orch-phase">{phase(e.type)}</span> {message(e)}
              </div>
            </div>
          ))}
        </details>
      )}
    </div>
  );
}
