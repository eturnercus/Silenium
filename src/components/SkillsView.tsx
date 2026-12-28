import { useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { api, isAndroid, Skill } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { useSkills } from "../hooks/useSkills";
import { confirmDialog } from "../utils/dialogs";
import { Icon } from "./ui/Icon";

type Draft = { id?: string; name: string; description: string; instructions: string };

const EXAMPLES = ["review", "brief", "factcheck"] as const;

export function SkillsView() {
  const { t } = useTranslation();
  const { skills, refresh } = useSkills();
  const { chats, settings, updateChat, setSettings } = useAppStore();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  const act = async (work: () => Promise<unknown>) => {
    setError("");
    setNote("");
    try {
      await work();
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const save = (d: Draft) =>
    act(async () => {
      const saved = await api.saveSkill(d);
      setDraft(null);
      setNote(t("skills.savedNote", { name: saved.name }));
    });

  const importFrom = async (directory: boolean) => {
    const path = await open({
      directory,
      multiple: false,
      filters: directory ? undefined : [{ name: "Markdown", extensions: ["md", "txt"] }],
    });
    if (typeof path !== "string") return;
    await act(async () => {
      const added = await api.importSkill(path);
      setNote(t("skills.importedNote", { name: added.name }));
    });
  };

  // Вместе со скилом убираются ссылки на него из чатов и команд.
  const remove = async (s: Skill) => {
    if (!(await confirmDialog(t("skills.deleteConfirm", { name: s.name })))) return;
    await act(async () => {
      await api.deleteSkill(s.id);
      if (draft?.id === s.id) setDraft(null);
      for (const c of chats) {
        if (c.skills?.includes(s.id)) updateChat(c.id, { skills: c.skills.filter((id) => id !== s.id) });
      }
      if (settings?.agentGroups.some((g) => g.members.some((m) => m.skills?.includes(s.id)))) {
        const agentGroups = settings.agentGroups.map((g) => ({
          ...g,
          members: g.members.map((m) => ({ ...m, skills: (m.skills ?? []).filter((id) => id !== s.id) })),
        }));
        await api.updateSettings({ ...settings, agentGroups });
        setSettings({ ...settings, agentGroups });
      }
    });
  };

  const usage = (id: string) => {
    const inChats = chats.filter((c) => c.skills?.includes(id)).length;
    const inAgents = (settings?.agentGroups ?? []).flatMap((g) => g.members).filter((m) => m.skills?.includes(id)).length;
    return inChats + inAgents ? t("skills.usage", { chats: inChats, agents: inAgents }) : t("skills.unused");
  };

  return (
    <div className="page">
      <div className="page-head">
        <p className="page-intro-desc">{t("skills.intro")}</p>
        <div className="row">
          {!isAndroid() && (<>
          <button type="button" className="m3-outlined-btn" onClick={() => void importFrom(false)}>{t("skills.importFile")}</button>
          <button type="button" className="m3-outlined-btn" onClick={() => void importFrom(true)}>
            <Icon name="folder" />{t("skills.importFolder")}
          </button>
          </>)}
          <button type="button" className="m3-filled-btn" onClick={() => setDraft({ name: "", description: "", instructions: "" })}>
            <Icon name="plus" />{t("skills.create")}
          </button>
        </div>
      </div>

      {error && <p className="field-error" role="alert">{error}</p>}
      {note && <p className="models-msg" role="status">{note}</p>}

      {draft && (
        <form className="card skill-editor" onSubmit={(e) => { e.preventDefault(); void save(draft); }}>
          <div className="form-row">
            <label className="form-label" htmlFor="skill-name">{t("skills.name")}</label>
            <input id="skill-name" className="m3-input" autoFocus value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          </div>
          <div className="form-row">
            <label className="form-label" htmlFor="skill-desc">{t("skills.description")}</label>
            <input id="skill-desc" className="m3-input" value={draft.description} placeholder={t("skills.descriptionPh")}
              onChange={(e) => setDraft({ ...draft, description: e.target.value })} />
          </div>
          <div className="form-row">
            <label className="form-label" htmlFor="skill-text">{t("skills.instructions")}</label>
            <textarea id="skill-text" className="m3-input" value={draft.instructions} placeholder={t("skills.instructionsPh")}
              onChange={(e) => setDraft({ ...draft, instructions: e.target.value })} />
            <p className="field-hint">{t("skills.limitHint")}</p>
          </div>
          <div className="row">
            <button type="submit" className="m3-filled-btn" disabled={!draft.name.trim() || !draft.instructions.trim()}>{t("skills.save")}</button>
            <button type="button" className="m3-outlined-btn" onClick={() => setDraft(null)}>{t("chat.cancel")}</button>
          </div>
        </form>
      )}

      {skills.map((s) => (
        <div key={s.id} className="skill-row">
          <div className="grow">
            <h3>{s.name}</h3>
            {s.description && <p>{s.description}</p>}
            <p className="field-hint">
              {s.byModel && `${t("skills.byModel")} `}
              {usage(s.id)}
              {s.files.length > 0 && ` ${t("skills.files", { count: s.files.length })}`}
              {s.truncated && ` ${t("skills.truncated")}`}
            </p>
          </div>
          <button type="button" className="icon-btn" title={t("skills.edit")} aria-label={t("skills.edit")} onClick={() => setDraft({ ...s })}><Icon name="edit" /></button>
          <button type="button" className="icon-btn danger" title={t("skills.delete")} aria-label={t("skills.delete")} onClick={() => void remove(s)}><Icon name="trash" /></button>
        </div>
      ))}

      {!draft && skills.length < 3 && (
        <>
          <h3 className="section-title">{t(skills.length ? "skills.examplesTitle" : "skills.emptyTitle")}</h3>
          <div className="skill-examples">
            {EXAMPLES.map((id) => (
              <div key={id} className="card">
                <h3>{t(`skills.examples.${id}.name`)}</h3>
                <p>{t(`skills.examples.${id}.description`)}</p>
                <button type="button" className="m3-outlined-btn sm" onClick={() => setDraft({
                  name: t(`skills.examples.${id}.name`),
                  description: t(`skills.examples.${id}.description`),
                  instructions: t(`skills.examples.${id}.instructions`),
                })}>{t("skills.useExample")}</button>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
