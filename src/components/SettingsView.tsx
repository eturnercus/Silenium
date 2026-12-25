import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store/appStore";
import { api, AppSettings } from "../api/tauri";
import { isTauri } from "../api/browserFallback";
import i18n from "../i18n";
import { applyUiTheme } from "../utils/theme";
import { confirmDialog } from "../utils/dialogs";
import { SettingNumber, SettingSelect, SettingSlider, SettingText, SettingToggle } from "./ui/SettingField";
import { InferenceRuntimePanel } from "./settings/InferenceRuntimePanel";
import { Field, SETTINGS } from "./settings/settingsSchema";
import { Icon } from "./ui/Icon";
import "./ui/ui.css";

export function SettingsView() {
  const { t } = useTranslation();
  const settings = useAppStore((s) => s.settings);
  const setSettings = useAppStore((s) => s.setSettings);
  const [tab, setTab] = useState("system");
  const [draft, setDraft] = useState(settings);
  const [status, setStatus] = useState<"idle" | "dirty" | "saved">("idle");
  const [error, setError] = useState("");
  const [search, setSearch] = useState("");

  // Тема видна сразу; если уйти без сохранения, вернётся прежняя.
  useEffect(() => {
    applyUiTheme(draft?.ui ?? {});
    return () => applyUiTheme(useAppStore.getState().settings?.ui ?? {});
  }, [draft?.ui]);

  if (!draft) return null;

  const update = (f: Field, value: unknown) => {
    setDraft((prev) => prev && { ...prev, [f.s]: { ...prev[f.s], [f.k]: value } });
    setStatus("dirty");
  };

  const apply = async (load: () => Promise<AppSettings>) => {
    setError("");
    try {
      const next = await load();
      setDraft(next);
      setSettings(next);
      setStatus("saved");
      if (next.language !== i18n.language) {
        await i18n.changeLanguage(next.language);
        localStorage.setItem("silenium-lang", next.language);
      }
    } catch (e) {
      setError(String(e));
    }
  };

  const save = () =>
    apply(async () => {
      await api.updateSettings(draft);
      return isTauri() ? api.getSettings() : draft;
    });

  const reset = async () => {
    if (await confirmDialog(t("settings.resetConfirm"))) await apply(api.resetSettings);
  };

  const title = (f: Field) => t(`settings.fields.${f.s}.${f.k}.title`);
  const desc = (f: Field) => t(`settings.fields.${f.s}.${f.k}.desc`, { defaultValue: "" });

  const query = search.trim().toLowerCase();
  const all = Object.values(SETTINGS).flatMap((x) => x.fields);
  const fields = query
    ? all.filter((f) => `${title(f)} ${desc(f)}`.toLowerCase().includes(query))
    : SETTINGS[tab].fields;

  const render = (f: Field) => {
    const value = draft[f.s]?.[f.k];
    const common = { title: title(f), desc: desc(f) || undefined };
    const onChange = (v: unknown) => update(f, v);
    const key = `${f.s}.${f.k}`;
    switch (f.type) {
      case "toggle":
        return <SettingToggle key={key} {...common} value={Boolean(value)} onChange={onChange} />;
      case "number":
        return <SettingNumber key={key} {...common} value={Number(value ?? f.min)} min={f.min} max={f.max} step={f.step} onChange={onChange} />;
      case "slider":
        return <SettingSlider key={key} {...common} value={Number(value ?? f.min)} min={f.min} max={f.max} step={f.step} onChange={onChange} />;
      case "select":
        return (
          <SettingSelect
            key={key}
            {...common}
            value={String(value ?? f.options[0])}
            options={f.options.map((v) => ({ v, l: t(`settings.options.${f.k}.${v}`, { defaultValue: v }) }))}
            onChange={onChange}
          />
        );
      case "text":
        return <SettingText key={key} {...common} value={String(value ?? "")} multiline={f.multiline} onChange={onChange} />;
      case "lines":
        return (
          <SettingText
            key={key}
            {...common}
            multiline
            value={((value as string[] | undefined) ?? []).join("\n")}
            onChange={(v) => onChange(v.split("\n").map((x) => x.trimStart()))}
          />
        );
    }
  };

  const runtime = (draft.inference?.ggufRuntime as string) || "silenium_core";

  return (
    <div className="settings">
      <div className="settings-toolbar">
        <input
          className="settings-search"
          type="search"
          aria-label={t("settings.search")}
          placeholder={t("settings.search")}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <div className="settings-toolbar-actions">
          {error && <span className="field-error" role="alert">{error}</span>}
          {status === "saved" && <span className="badge badge-green">{t("settings.saved")}</span>}
          {status === "dirty" && <span className="badge badge-warn">{t("settings.unsaved")}</span>}
          <button type="button" className="btn btn-danger" onClick={reset}>{t("settings.reset")}</button>
          <button type="button" className="btn btn-primary" onClick={save} disabled={status !== "dirty"}>
            {t("settings.save")}
          </button>
        </div>
      </div>
      <div className="settings-body">
        <nav className="settings-nav scroll-y">
          {Object.entries(SETTINGS).map(([id, { icon }]) => (
            <button
              type="button"
              key={id}
              className={`settings-nav-item ${!query && tab === id ? "active" : ""}`}
              onClick={() => { setSearch(""); setTab(id); }}
            >
              <Icon name={icon} />{t(`settings.tabs.${id}`)}
            </button>
          ))}
        </nav>
        <div className="settings-content scroll-y">
          {!query && tab === "inference" && (
            <>
              <SettingSelect
                title={t("settings.fields.inference.ggufRuntime.title")}
                desc={t("settings.fields.inference.ggufRuntime.desc")}
                value={runtime}
                options={["silenium_core", "llama_cli"].map((v) => ({ v, l: t(`settings.options.ggufRuntime.${v}`) }))}
                onChange={(v) => update({ s: "inference", k: "ggufRuntime", type: "text" }, v)}
              />
              <InferenceRuntimePanel ggufRuntime={settings?.inference?.ggufRuntime as string} />
            </>
          )}
          {!query && tab === "appearance" && (
            <SettingSelect
              title={t("settings.language")}
              value={draft.language}
              options={[{ v: "ru", l: "Русский" }, { v: "en", l: "English" }]}
              onChange={(language) => { setDraft({ ...draft, language }); setStatus("dirty"); }}
            />
          )}
          {fields.map(render)}
          {fields.length === 0 && <p className="field-hint">{t("settings.nothingFound")}</p>}
        </div>
      </div>
    </div>
  );
}
