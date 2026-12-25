import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store/appStore";
import { api, LtmEntry, StmEntry } from "../api/tauri";
import { isTauri } from "../api/browserFallback";

export function MemoryView() {
  const { t } = useTranslation();
  const chats = useAppStore((s) => s.chats);
  const activeChatId = useAppStore((s) => s.activeChatId);
  const [chatId, setChatId] = useState(activeChatId ?? chats[0]?.id ?? "");
  const [toChat, setToChat] = useState("");
  const [stm, setStm] = useState<StmEntry[]>([]);
  const [ltm, setLtm] = useState<LtmEntry[]>([]);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [note, setNote] = useState("");

  const load = useCallback(async () => {
    if (!chatId || !isTauri()) return;
    try {
      const [s, l] = await Promise.all([api.getMemoryStm(chatId), api.getMemoryLtm(chatId)]);
      setStm(s);
      setLtm(l);
      setPicked(new Set());
    } catch (e) {
      setNote(String(e));
    }
  }, [chatId]);

  useEffect(() => {
    void load();
  }, [load]);

  const toggle = (id: string) =>
    setPicked((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const transfer = async () => {
    try {
      const { moved } = await api.transferMemory([...picked], toChat);
      setNote(t("memory.moved", { count: moved }));
      await load();
    } catch (e) {
      setNote(String(e));
    }
  };

  const consolidate = async () => {
    try {
      const model = chats.find((c) => c.id === chatId)?.modelId ?? "";
      const entry = await api.consolidateMemory(chatId, model);
      setNote(t(entry ? "memory.consolidated" : "memory.nothingToConsolidate"));
      await load();
    } catch (e) {
      setNote(String(e));
    }
  };

  return (
    <div className="page">
      <p className="page-intro page-intro-desc">{t("memory.pageIntro")}</p>
      <ChatSelect label={t("memory.fromChat")} value={chatId} chats={chats} onChange={setChatId} />
      {note && <p className="field-hint" role="status">{note}</p>}
      <div className="memory-grid">
        <div className="card">
          <h3>{t("memory.stm")}</h3>
          <div className="scroll-y memory-list">
            {stm.length === 0 ? <p className="field-hint">{t("memory.empty")}</p> : stm.map((e, i) => (
              <div key={i} className="mem-entry">
                <span className="badge badge-blue">{t(`memory.role.${e.role}`, { defaultValue: e.role })}</span>
                <p>{e.content.slice(0, 200)}</p>
                <small>≈ {e.tokens} {t("memory.tokens")}</small>
              </div>
            ))}
          </div>
          <button type="button" className="btn btn-secondary" onClick={consolidate} disabled={stm.length === 0}>
            {t("memory.consolidate")}
          </button>
        </div>
        <div className="card">
          <h3>{t("memory.ltm")}</h3>
          <div className="scroll-y memory-list">
            {ltm.length === 0 ? <p className="field-hint">{t("memory.empty")}</p> : ltm.map((e) => (
              <label key={e.id} className="mem-entry mem-pick">
                <input type="checkbox" checked={picked.has(e.id)} disabled={!e.transferable} onChange={() => toggle(e.id)} />
                <span>
                  <p>{e.content.slice(0, 200)}</p>
                  <small>{t("memory.importance")}: {Math.round(e.importance * 100)}%</small>
                </span>
              </label>
            ))}
          </div>
          <ChatSelect label={t("memory.toChat")} value={toChat} chats={chats.filter((c) => c.id !== chatId)} onChange={setToChat} />
          <button type="button" className="btn btn-primary" onClick={transfer} disabled={!toChat || toChat === chatId || picked.size === 0}>
            {t("memory.transfer")} ({picked.size})
          </button>
        </div>
      </div>
    </div>
  );
}

function ChatSelect({ label, value, chats, onChange }: {
  label: string; value: string; chats: { id: string; title: string }[]; onChange: (v: string) => void;
}) {
  return (
    <div className="field">
      <label className="label">
        {label}
        <select className="m3-input" value={value} onChange={(e) => onChange(e.target.value)}>
          <option value="">—</option>
          {chats.map((c) => <option key={c.id} value={c.id}>{c.title}</option>)}
        </select>
      </label>
    </div>
  );
}
