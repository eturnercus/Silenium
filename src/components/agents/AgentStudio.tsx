import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../store/appStore";
import { AgentGroup, AgentMember } from "../../api/tauri";
import { EmptyState } from "../ui/EmptyState";
import {
  AGENT_ROLES, AGENT_TOOLS, ORCHESTRATION_STRATEGIES,
  CONFLICT_MODES, TRIGGER_CONDITIONS,
} from "../../constants/agents";
import { OrchestrationMonitor } from "./OrchestrationMonitor";
import { AgentSystemsGuide } from "./AgentSystemsGuide";
import { ModelSelect } from "../models/ModelSelect";
import { useModels } from "../../hooks/useModels";
import { SkillPicker } from "../skills/SkillPicker";
import { Icon } from "../ui/Icon";
import { ModeDiagram } from "./ModeDiagram";
import { createDefaultAgentGroup } from "../../constants/defaultAgentGroup";
import { applyRoleDefaults, roleDefaultPrompt } from "../../constants/rolePrompts";
import { api } from "../../api/tauri";
import { confirmDialog, errorDialog } from "../../utils/dialogs";

function cloneMember(member: AgentMember, nameSuffix?: string): AgentMember {
  return {
    ...member,
    id: `agent-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    name: nameSuffix ? `${member.name} ${nameSuffix}` : member.name,
    permissions: { ...member.permissions },
    resources: member.resources
      ? { ...member.resources }
      : member.resources,
    tools: [...(member.tools || [])],
    skills: [...(member.skills || [])],
  };
}

function cloneGroup(group: AgentGroup, t: (k: string) => string): AgentGroup {
  return {
    ...group,
    id: `group-${Date.now()}`,
    name: `${group.name} (${t("agents.copySuffix")})`,
    members: group.members.map((m) => cloneMember(m)),
  };
}

function newMember(lang: "ru" | "en"): AgentMember {
  return {
    id: `agent-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    name: "Agent",
    role: "worker",
    modelId: "default",
    permissions: {
      internet: false, screen: false, stm: true, ltm: true,
      canDelegate: false, files: false, tools: true, veto: false,
    },
    resources: {
      ramLimitMb: 8192, maxTokens: 1536,
      temperature: 0.7, executionOrder: 0,
    },
    tools: ["memory_query", "calculator"],
    skills: [],
    trigger: "always",
    triggerKeyword: "",
    systemPrompt: roleDefaultPrompt("worker", lang),
    systemPromptCustomized: false,
  };
}

export function AgentStudio() {
  const { t, i18n } = useTranslation();
  const lang = i18n.language === "ru" ? "ru" : "en";
  const { settings, setSettings, selectedGroupId, setSelectedGroupId, pushMonitorEvent } = useAppStore();
  const [tab, setTab] = useState<"groups" | "editor" | "monitor">("groups");
  const [saveError, setSaveError] = useState("");
  const [runPrompt, setRunPrompt] = useState("");
  const [result, setResult] = useState<{ text: string; failed: boolean } | null>(null);
  const [running, setRunning] = useState(false);
  const [guideOpen, setGuideOpen] = useState(false);
  const [focusMemberId, setFocusMemberId] = useState<string | null>(null);

  const groups = (settings?.agentGroups || []);

  const selected = groups.find((g) => g.id === selectedGroupId) || groups[0];

  // Окно обновляется сразу, на диск правки уходят, когда ввод прервался.
  const saveTimer = useRef<ReturnType<typeof setTimeout>>();
  const flush = async () => {
    if (saveTimer.current === undefined) return;
    clearTimeout(saveTimer.current);
    saveTimer.current = undefined;
    const current = useAppStore.getState().settings;
    try {
      if (current) await api.updateSettings(current);
      setSaveError("");
    } catch (e) {
      setSaveError(String(e));
    }
  };
  useEffect(() => () => void flush(), []);

  const saveGroups = (next: AgentGroup[]) => {
    const current = useAppStore.getState().settings;
    if (!current) return;
    setSettings({ ...current, agentGroups: next });
    clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => void flush(), 600);
  };

  const addGroup = () => {
    const g = {
      id: `group-${Date.now()}`,
      name: t("agents.newGroup"),
      enabled: true,
      orchestrationMode: "sequential",
      members: [newMember(lang), newMember(lang)],
      maxRounds: 3,
      consensusThreshold: 0.7,
      conflictMode: "consensus",
      timeoutSec: 600,
      feedbackLoops: false,
      taskDecomposition: false,
    };
    saveGroups([...groups, g]);
    setSelectedGroupId(g.id);
    setTab("editor");
  };

  const updateGroup = (patch: Partial<AgentGroup>) => {
    if (!selected) return;
    saveGroups(groups.map((g) => (g.id === selected.id ? { ...g, ...patch } : g)));
  };

  const updateMember = (memberId: string, patch: Partial<AgentMember>) => {
    if (!selected) return;
    updateGroup({
      members: selected.members.map((m) =>
        m.id === memberId ? { ...m, ...patch } : m
      ),
    });
  };

  const deleteGroup = async (groupId: string) => {
    if (!(await confirmDialog(t("agents.deleteGroupConfirm")))) return;
    const next = groups.filter((g) => g.id !== groupId);
    saveGroups(next);
    if (selectedGroupId === groupId) {
      setSelectedGroupId(next[0]?.id ?? null);
    }
  };

  const duplicateGroup = (group: AgentGroup) => {
    const copy = cloneGroup(group, t);
    saveGroups([...groups, copy]);
    setSelectedGroupId(copy.id);
    setTab("editor");
  };

  const copyGroupJson = async (group: AgentGroup) => {
    await navigator.clipboard.writeText(JSON.stringify(group, null, 2));
    pushMonitorEvent({
      id: `copy-${Date.now()}`,
      timestamp: new Date().toISOString(),
      type: "info",
      message: t("agents.copiedGroup"),
      status: "ok",
    });
  };

  const pasteGroupJson = async () => {
    try {
      const raw = await navigator.clipboard.readText();
      const parsed = JSON.parse(raw) as AgentGroup;
      if (!Array.isArray(parsed.members)) throw new Error("invalid");
      // В чужом JSON могут отсутствовать поля: недостающее берём из новой команды.
      const members = parsed.members.map((m) => {
        const base = newMember(lang);
        return {
          ...base,
          ...m,
          permissions: { ...base.permissions, ...m.permissions },
          resources: { ...base.resources, ...m.resources },
        };
      });
      const imported = cloneGroup(
        { ...createDefaultAgentGroup(lang), ...parsed, members, name: parsed.name || t("agents.newGroup") },
        t
      );
      saveGroups([...groups, imported]);
      setSelectedGroupId(imported.id);
      setTab("editor");
    } catch {
      void errorDialog(t("agents.pasteGroupError"));
    }
  };

  const runTeam = async () => {
    if (!selected || !runPrompt.trim()) return;
    setRunning(true);
    setResult(null);
    setTab("monitor");
    try {
      await flush();
      const task = await api.runAgentTeam({ groupId: selected.id, prompt: runPrompt });
      setResult({ text: task.finalResponse || t(`chat.taskStatus.${task.status}`), failed: task.status !== "completed" });
    } catch (e) {
      setResult({ text: String(e), failed: true });
    }
    setRunning(false);
  };

  const wantsWeb = selected?.members.some((m) => m.permissions.internet && m.tools?.includes("web_search"));
  const openEditor = (id: string) => {
    setSelectedGroupId(id);
    setTab("editor");
  };

  return (
    <div className="agent-studio">
      <div className="agent-studio-toolbar">
        <div className="m3-tabs">
          {(["groups", "editor", "monitor"] as const).map((id) => (
            <button key={id} type="button" className={`m3-tab ${tab === id ? "active" : ""}`} onClick={() => setTab(id)}>{t(`agents.tabs.${id}`)}</button>
          ))}
        </div>
        <button type="button" className={`m3-outlined-btn${guideOpen ? " active" : ""}`} aria-expanded={guideOpen} onClick={() => setGuideOpen((v) => !v)}>
          <Icon name="help" />{t("agents.guide.title")}
        </button>
      </div>

      <div className="page">
        {saveError && <p className="field-error" role="alert">{saveError}</p>}
        {guideOpen && (
          <AgentSystemsGuide
            open={guideOpen}
            onOpenChange={setGuideOpen}
            selectedMember={selected?.members.find((m) => m.id === focusMemberId)}
            onApplyRole={(roleId) => {
              const m = selected?.members.find((x) => x.id === focusMemberId);
              if (m) updateMember(m.id, { ...applyRoleDefaults(m, roleId, lang), systemPromptCustomized: false });
            }}
          />
        )}

        {tab === "groups" && (
          <>
            <div className="page-head">
              <p className="page-intro-desc">{t("agents.subtitle")}</p>
              <div className="row">
                <button type="button" className="m3-outlined-btn" onClick={pasteGroupJson}>{t("agents.pasteGroup")}</button>
                <button type="button" className="m3-filled-btn" onClick={addGroup}><Icon name="plus" />{t("agents.addGroup")}</button>
              </div>
            </div>
            {groups.length === 0 && (
              <EmptyState icon="agents" title={t("agents.emptyTitle")} description={t("agents.emptyDesc")} />
            )}
            <div className="agent-grid">
              {groups.map((g) => (
                <div key={g.id} className="m3-card agent-group-card">
                  <div
                    className="agent-group-card-body"
                    onClick={() => openEditor(g.id)}
                    onKeyDown={(e) => e.key === "Enter" && openEditor(g.id)}
                    role="button"
                    tabIndex={0}
                  >
                    <ModeDiagram mode={g.orchestrationMode} />
                    <h3>{g.name}</h3>
                    <p>{ORCHESTRATION_STRATEGIES.find((s) => s.id === g.orchestrationMode)?.[lang]}</p>
                    <p className="roles">{g.members.map((m) => m.name).join(", ")}</p>
                  </div>
                  <div className="agent-group-card-actions">
                    <button type="button" className="icon-btn" title={t("agents.copyGroupTip")} aria-label={t("agents.copyGroupTip")} onClick={() => copyGroupJson(g)}><Icon name="copy" /></button>
                    <button type="button" className="icon-btn" title={t("agents.duplicateGroupTip")} aria-label={t("agents.duplicateGroupTip")} onClick={() => duplicateGroup(g)}><Icon name="duplicate" /></button>
                    <button type="button" className="icon-btn danger" title={t("agents.deleteGroupTip")} aria-label={t("agents.deleteGroupTip")} onClick={() => deleteGroup(g.id)}><Icon name="trash" /></button>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}

        {tab === "editor" && !selected && (
          <EmptyState icon="agents" title={t("agents.emptyTitle")} description={t("agents.emptyDesc")} />
        )}
        {tab === "editor" && selected && (
          <>
            <div className="form-row">
              <label className="form-label" htmlFor="team-name">{t("agents.groupName")}</label>
              <div className="row">
                <input id="team-name" className="grow" value={selected.name} onChange={(e) => updateGroup({ name: e.target.value })} />
                <button type="button" className="icon-btn" title={t("agents.copyGroupTip")} aria-label={t("agents.copyGroupTip")} onClick={() => copyGroupJson(selected)}><Icon name="copy" /></button>
                <button type="button" className="icon-btn" title={t("agents.duplicateGroupTip")} aria-label={t("agents.duplicateGroupTip")} onClick={() => duplicateGroup(selected)}><Icon name="duplicate" /></button>
                <button type="button" className="icon-btn danger" title={t("agents.deleteGroupTip")} aria-label={t("agents.deleteGroupTip")} onClick={() => deleteGroup(selected.id)}><Icon name="trash" /></button>
              </div>
            </div>

            <h3 className="section-title">{t("agents.orchestration")}</h3>
            <div className="mode-picker" role="radiogroup" aria-label={t("agents.orchestration")}>
              {ORCHESTRATION_STRATEGIES.map((s) => (
                <button key={s.id} type="button" role="radio" className="mode-tile" data-mode={s.id}
                  aria-checked={selected.orchestrationMode === s.id} onClick={() => updateGroup({ orchestrationMode: s.id })}>
                  <ModeDiagram mode={s.id} />{s[lang]}
                </button>
              ))}
            </div>
            <p className="mode-note">{t(`agents.modeDesc.${selected.orchestrationMode}`)}</p>

            <h3 className="section-title">{t("agents.membersTitle")}</h3>
            {selected.members.map((m) => (
              <MemberEditor key={m.id} member={m} lang={lang} t={t}
                onFocusMember={() => setFocusMemberId(m.id)}
                onOpenHelp={() => { setFocusMemberId(m.id); setGuideOpen(true); }}
                onChange={(p) => updateMember(m.id, p)}
                onRemove={() => updateGroup({ members: selected.members.filter((x) => x.id !== m.id) })}
                onDuplicate={() => updateGroup({
                  members: [...selected.members, cloneMember(m, t("agents.copySuffix"))],
                })}
                onCopyJson={() => navigator.clipboard.writeText(JSON.stringify(m, null, 2))}
              />
            ))}
            <button type="button" className="m3-outlined-btn" onClick={() => updateGroup({ members: [...selected.members, newMember(lang)] })}>
              <Icon name="plus" />{t("agents.addMember")}
            </button>

            <h3 className="section-title">{t("agents.groupSettings")}</h3>
            <div className="grid-2">
              <div className="form-row">
                <label className="form-label" htmlFor="team-conflict">{t("agents.conflictMode")}</label>
                <select id="team-conflict" className="m3-input" value={selected.conflictMode || "consensus"} onChange={(e) => updateGroup({ conflictMode: e.target.value })}>
                  {CONFLICT_MODES.map((c) => <option key={c.id} value={c.id}>{c[lang]}</option>)}
                </select>
              </div>
              <div className="form-row">
                <label className="form-label" htmlFor="team-rounds">{t("agents.maxRounds")}</label>
                <input id="team-rounds" type="number" className="m3-input" min={1} max={20} value={selected.maxRounds} onChange={(e) => updateGroup({ maxRounds: Math.min(20, Math.max(1, Number(e.target.value))) })} />
              </div>
              <div className="form-row">
                <label className="form-label" htmlFor="team-timeout">{t("agents.timeout")}</label>
                <input id="team-timeout" type="number" className="m3-input" value={selected.timeoutSec ?? 120} min={0} onChange={(e) => updateGroup({ timeoutSec: Math.max(0, Number(e.target.value)) })} />
              </div>
              <div className="form-row">
                <label className="form-label" htmlFor="team-consensus">{t("agents.consensus")}</label>
                <input id="team-consensus" type="number" step={0.05} min={0} max={1} className="m3-input" value={selected.consensusThreshold ?? 0.7} onChange={(e) => updateGroup({ consensusThreshold: Math.min(1, Math.max(0, Number(e.target.value))) })} />
              </div>
            </div>
            <div className="row">
              <label className="check">
                <input type="checkbox" checked={selected.feedbackLoops ?? true} onChange={(e) => updateGroup({ feedbackLoops: e.target.checked })} />
                {t("agents.feedbackLoops")}
              </label>
              <label className="check">
                <input type="checkbox" checked={selected.taskDecomposition ?? true} onChange={(e) => updateGroup({ taskDecomposition: e.target.checked })} />
                {t("agents.taskDecomposition")}
              </label>
            </div>

            <div className="m3-card run-box">
              <label className="form-label" htmlFor="team-task">{t("agents.prompt")}</label>
              <textarea id="team-task" className="m3-input" rows={3} value={runPrompt} onChange={(e) => setRunPrompt(e.target.value)} />
              {wantsWeb && !settings?.network?.allowInternet && <p className="field-hint">{t("agents.webOffHint")}</p>}
              <div className="row">
                <button type="button" className="m3-filled-btn" onClick={runTeam} disabled={running || !runPrompt.trim()}>{t("agents.runTeam")}</button>
                {running && (
                  <button type="button" className="m3-outlined-btn danger" onClick={() => api.stopAgentTeam().catch(() => {})}>{t("agents.stopTeam")}</button>
                )}
              </div>
            </div>
          </>
        )}

        {tab === "monitor" && result && (
          <div className={`m3-card form-row${result.failed ? " bubble-error" : ""}`}>
            <h3>{t("agents.results")}</h3>
            <div className="bubble-text">{result.text}</div>
          </div>
        )}
        {tab === "monitor" && <OrchestrationMonitor />}
      </div>
    </div>
  );
}

function MemberEditor({
  member, lang, t, onChange, onRemove, onDuplicate, onCopyJson, onFocusMember, onOpenHelp,
}: {
  member: AgentMember;
  lang: "ru" | "en";
  t: (k: string, o?: Record<string, unknown>) => string;
  onChange: (p: Partial<AgentMember>) => void;
  onRemove: () => void;
  onDuplicate: () => void;
  onCopyJson: () => void;
  onFocusMember: () => void;
  onOpenHelp: () => void;
}) {
  const { models } = useModels();
  // Новый агент раскрыт сразу, остальные свёрнуты до строки с ролью и моделью.
  const [open, setOpen] = useState(() => Date.now() - Number(member.id.split("-")[1]) < 1500);
  const res = member.resources;
  const has = (tool: string) => (member.tools || []).includes(tool);
  const p = member.permissions;
  const blocked = [
    has("web_search") && !p.internet && "internet",
    (has("file_read") || has("file_write")) && !p.files && "files",
    (member.tools || []).some((x) => x.startsWith("browser_")) && !(p.internet && p.screen) && "screen",
    has("delegate") && !p.canDelegate && "canDelegate",
    (has("memory_query") || has("memory_save")) && !p.ltm && "ltm",
  ].filter(Boolean) as string[];
  const model = models.find((m) => m.id === member.modelId)?.name ?? (member.modelId === "default" ? t("models.default") : member.modelId);
  const toggleOpen = () => {
    setOpen(!open);
    onFocusMember();
  };

  return (
    <div className="m3-card member">
      <div className="member-head">
        <button type="button" className="icon-btn fold" aria-expanded={open} aria-label={member.name} onClick={toggleOpen}><Icon name="chevron" /></button>
        <input className="m3-input" value={member.name} aria-label={t("agents.memberName")} onChange={(e) => onChange({ name: e.target.value })} />
        <span className="summary" onClick={toggleOpen}>{AGENT_ROLES.find((r) => r.id === member.role)?.[lang] ?? member.role}, {model}</span>
        <button type="button" className="icon-btn" title={t("agents.guide.title")} aria-label={t("agents.guide.title")} onClick={onOpenHelp}><Icon name="help" /></button>
        <button type="button" className="icon-btn" title={t("agents.copyMemberTip")} aria-label={t("agents.copyMemberTip")} onClick={onCopyJson}><Icon name="copy" /></button>
        <button type="button" className="icon-btn" title={t("agents.duplicateMemberTip")} aria-label={t("agents.duplicateMemberTip")} onClick={onDuplicate}><Icon name="duplicate" /></button>
        <button type="button" className="icon-btn danger" title={t("agents.removeMember")} aria-label={t("agents.removeMember")} onClick={onRemove}><Icon name="trash" /></button>
      </div>
      {open && (
        <div className="member-body">
          <ModelSelect
            label={t("agents.model")}
            value={member.modelId}
            onChange={(modelId) => onChange({ modelId })}
          />

          <div className="grid-2">
            <div className="form-row">
              <label className="form-label">{t("agents.role")}</label>
              <select className="m3-input" value={member.role} onChange={(e) => {
                const roleId = e.target.value;
                onChange(applyRoleDefaults(member, roleId, lang));
              }}>
                {AGENT_ROLES.map((r) => <option key={r.id} value={r.id}>{r[lang]}</option>)}
              </select>
            </div>
            <div className="form-row">
              <label className="form-label">{t("agents.trigger")}</label>
              <select className="m3-input" value={member.trigger || "always"} onChange={(e) => onChange({ trigger: e.target.value })}>
                {TRIGGER_CONDITIONS.map((tr) => <option key={tr.id} value={tr.id}>{tr[lang]}</option>)}
              </select>
            </div>
          </div>

          {member.trigger === "keyword" && (
            <div className="form-row">
              <label className="form-label">{t("agents.triggerKeyword")}</label>
              <input className="m3-input" value={member.triggerKeyword} onChange={(e) => onChange({ triggerKeyword: e.target.value })} />
            </div>
          )}

          <div className="form-row">
            <label className="form-label">{t("agents.systemPrompt")}</label>
            <textarea
              className="m3-input"
              rows={3}
              value={member.systemPrompt || ""}
              onChange={(e) => onChange({ systemPrompt: e.target.value, systemPromptCustomized: true })}
              placeholder={t("agents.systemPromptPh")}
            />
            {!member.systemPromptCustomized && (
              <p className="field-hint">{t("agents.roleAutoPrompt")}</p>
            )}
          </div>

          <div className="form-row">
            <label className="form-label">{t("agents.tools")}</label>
            <div className="chips">
              {AGENT_TOOLS.map((tool) => {
                const active = (member.tools || []).includes(tool.id);
                return (
                  <button key={tool.id} type="button" className={`m3-chip ${active ? "active" : ""}`}
                    onClick={() => {
                      const tools = member.tools || [];
                      onChange({ tools: active ? tools.filter((x) => x !== tool.id) : [...tools, tool.id] });
                    }}>
                    {tool[lang]}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="form-row">
            <label className="form-label">{t("agents.permissions")}</label>
            <div className="chips">
              {(["internet", "screen", "files", "tools", "canDelegate", "veto", "stm", "ltm"] as const).map((key) => {
                const val = member.permissions[key];
                return (
                  <button key={key} type="button" className={`m3-chip ${val ? "active" : ""}`}
                    onClick={() => onChange({
                      permissions: { ...member.permissions, [key]: !val },
                    })}>
                    {t(`agents.perm.${key}`)}
                  </button>
                );
              })}
            </div>
            {blocked.length > 0 && (
              <p className="field-hint">{t("agents.blockedTools", { list: blocked.map((k) => t(`agents.perm.${k}`)).join(", ") })}</p>
            )}
          </div>

          <SkillPicker value={member.skills || []} onChange={(skills) => onChange({ skills })} />

          <div className="grid-4">
            <div>
              <label className="form-label">{t("agents.order")}</label>
              <input type="number" min={0} className="m3-input" value={res.executionOrder} onChange={(e) => onChange({ resources: { ...res, executionOrder: Math.max(0, Number(e.target.value)) } })} />
            </div>
            <div>
              <label className="form-label">{t("chat.ramLimit")}</label>
              <input type="number" className="m3-input" value={res.ramLimitMb} onChange={(e) => onChange({ resources: { ...res, ramLimitMb: Number(e.target.value) } })} />
            </div>
            <div>
              <label className="form-label">{t("agents.maxTokens")}</label>
              <input type="number" className="m3-input" value={res.maxTokens} onChange={(e) => onChange({ resources: { ...res, maxTokens: Math.max(16, Number(e.target.value)) } })} />
            </div>
            <div>
              <label className="form-label">{t("chat.temperature")}</label>
              <input type="number" step={0.1} className="m3-input" value={res.temperature} onChange={(e) => onChange({ resources: { ...res, temperature: Number(e.target.value) } })} />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
