import { create } from "zustand";
import type { AppSettings } from "../api/tauri";
import { api } from "../api/tauri";
import i18n from "../i18n";

export interface MessageAttachment {
  name: string;
  mimeType: string;
  sizeBytes: number;
}

export interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  content: string;
  attachments?: MessageAttachment[];
  tokens?: number;
  promptTokens?: number;
  completionTokens?: number;
  latencyMs?: number;
  streaming?: boolean;
  thinking?: string;
  /** Необработанный текст потока, пока ответ не завершён. */
  raw?: string;
  cancelled?: boolean;
  /** Вместо ответа показано сообщение об ошибке. */
  error?: boolean;
  agentName?: string;
  meta?: Record<string, string | number | boolean | undefined>;
}

export interface ChatPermissions {
  internet: boolean;
  stm: boolean;
  ltm: boolean;
  camera: boolean;
  microphone: boolean;
  screen: boolean;
  files: boolean;
  tools: boolean;
}

export interface Chat {
  id: string;
  title: string;
  modelId: string;
  messages: ChatMessage[];
  permissions: ChatPermissions;
  memoryAccess: string;
  systemPrompt: string;
  agentGroupId?: string;
  workspacePath?: string;
  skills?: string[];
  ramLimitMb: number;
  maxTokens: number;
  temperature: number;
}

export interface MonitorEvent {
  id: string;
  timestamp: string;
  type: string;
  agentName?: string;
  agentId?: string;
  taskId?: string;
  message: string;
  status: "ok" | "error" | "running";
  streaming?: boolean;
  round?: number;
  orchestrationMode?: string;
  modelId?: string;
}

export interface ActiveAgentTask {
  taskId: string;
  groupId: string;
  groupName: string;
}

interface AppStore {
  phase: "language" | "onboarding" | "app";
  settings: AppSettings | null;
  chats: Chat[];
  activeChatId: string | null;
  activeView: string;
  onboardingStep: number;
  monitorEvents: MonitorEvent[];
  selectedGroupId: string | null;
  activeGenerationChatId: string | null;
  activeAgentTask: ActiveAgentTask | null;
  setPhase: (p: "language" | "onboarding" | "app") => void;
  setSettings: (s: AppSettings) => void;
  setActiveView: (v: string) => void;
  setOnboardingStep: (n: number) => void;
  setSelectedGroupId: (id: string | null) => void;
  addChat: () => string;
  setActiveChat: (id: string) => void;
  updateChat: (id: string, patch: Partial<Chat>) => void;
  addMessage: (chatId: string, msg: Omit<ChatMessage, "id"> & { id?: string }) => void;
  deleteChat: (chatId: string) => void;
  exportChat: (chatId: string) => string;
  setActiveGeneration: (chatId: string | null) => void;
  appendStreamDelta: (chatId: string, delta: string) => void;
  finalizeStreamMessage: (
    chatId: string,
    patch: {
      content?: string;
      tokens?: number;
      promptTokens?: number;
      completionTokens?: number;
      latencyMs?: number;
      error?: string;
      cancelled?: boolean;
      meta?: Record<string, string | number | boolean | undefined>;
    }
  ) => void;
  /** Закрывает ответы, которые остались незавершёнными. */
  closeOrphanStreamMessages: (chatId: string) => void;
  pushMonitorEvent: (e: MonitorEvent) => void;
  appendAgentStreamDelta: (
    taskId: string,
    agentId: string,
    agentName: string,
    delta: string
  ) => void;
  /** Без агента закрывает все незавершённые события задачи. */
  finalizeAgentStream: (taskId: string, agentId?: string) => void;
  clearMonitor: () => void;
  setActiveAgentTask: (task: ActiveAgentTask | null) => void;
  loadChats: () => void;
  persistChats: () => void;
}

const CHATS_KEY = "silenium-chats";
const ACTIVE_KEY = "silenium-active-chat";

const defaultPerms = (): ChatPermissions => ({
  internet: false, stm: true, ltm: true, camera: false,
  microphone: false, screen: false, files: true, tools: true,
});

function splitThinkingStream(combined: string): { thinking?: string; content: string } {
  const openTag = "<" + "think" + ">";
  const closeTag = "<" + "/" + "think" + ">";
  const lower = combined.toLowerCase();
  const open = lower.indexOf(openTag);
  const close = lower.indexOf(closeTag);
  if (open >= 0 && close > open) {
    return {
      thinking: combined.slice(open + openTag.length, close).trim(),
      content: combined.slice(close + closeTag.length).trim(),
    };
  }
  if (open >= 0 && close < 0) {
    return { thinking: combined.slice(open + openTag.length).trim(), content: "" };
  }
  return { content: combined };
}

const persist = (chats: Chat[], activeChatId: string | null) => {
  try {
    localStorage.setItem(CHATS_KEY, JSON.stringify(chats));
    if (activeChatId) localStorage.setItem(ACTIVE_KEY, activeChatId);
    else localStorage.removeItem(ACTIVE_KEY);
    storageFull = false;
  } catch (e) {
    // Чаты живут в памяти окна, но следующий запуск их не увидит: об этом надо сказать.
    if (!storageFull) console.error("Чаты не сохранены: закончилось место в хранилище", e);
    storageFull = true;
  }
};

let storageFull = false;

let persistTimer: ReturnType<typeof setTimeout> | undefined;

/** Во время ответа чаты сохраняются раз в секунду, а не на каждый кусочек текста. */
const persistSoon = () => {
  persistTimer ??= setTimeout(() => {
    persistTimer = undefined;
    const { chats, activeChatId } = useAppStore.getState();
    persist(chats, activeChatId);
  }, 1000);
};

/** Последние реплики чата для модели. Ошибки и пустые ответы в историю не входят. */
export function chatHistory(chat: Chat): { role: string; content: string }[] {
  return chat.messages
    .filter((m) => m.content.trim() && !m.error && !m.streaming)
    .slice(-40)
    .map((m) => ({ role: m.role, content: m.content }));
}

export const useAppStore = create<AppStore>((set, get) => ({
  phase: "language",
  settings: null,
  chats: [],
  activeChatId: null,
  activeView: "chats",
  onboardingStep: 0,
  monitorEvents: [],
  selectedGroupId: null,
  activeGenerationChatId: null,
  activeAgentTask: null,
  setPhase: (p) => set({ phase: p }),
  setSettings: (s) => set({ settings: s }),
  setActiveView: (v) => set({ activeView: v }),
  setOnboardingStep: (n) => set({ onboardingStep: n }),
  setSelectedGroupId: (id) => set({ selectedGroupId: id }),
  loadChats: () => {
    try {
      window.addEventListener("beforeunload", () => get().persistChats());
      const raw = localStorage.getItem(CHATS_KEY);
      const active = localStorage.getItem(ACTIVE_KEY);
      if (raw) {
        const chats = (JSON.parse(raw) as Chat[]).map((c) => ({
          ...c,
          modelId: c.modelId === "default" ? "silenium-starter" : c.modelId,
          messages: c.messages.map((m, i) => ({
            ...m,
            id: m.id ?? `legacy-${c.id}-${i}`,
            streaming: false,
            raw: undefined,
          })),
        }));
        const activeChatId =
          active && chats.some((c) => c.id === active) ? active : chats[0]?.id ?? null;
        set({ chats, activeChatId });
        persist(chats, activeChatId);
      }
    } catch { /* ignore */ }
  },
  persistChats: () => {
    const { chats, activeChatId } = get();
    persist(chats, activeChatId);
  },
  addChat: () => {
    const id = `chat-${Date.now()}`;
    const n = get().chats.length + 1;
    const chat: Chat = {
      id,
      title: `${i18n.t("chat.defaultTitle")} ${n}`,
      modelId: "silenium-starter",
      messages: [],
      permissions: { ...defaultPerms(), internet: get().settings?.network?.allowInternet === true },
      memoryAccess: "CHAT_ONLY",
      systemPrompt: "",
      ramLimitMb: 8192,
      maxTokens: 512,
      temperature: (get().settings?.inference?.temperature as number) ?? 0.3,
    };
    set((s) => {
      const chats = [...s.chats, chat];
      persist(chats, id);
      return { chats, activeChatId: id };
    });
    return id;
  },
  setActiveChat: (id) => {
    set({ activeChatId: id });
    persist(get().chats, id);
  },
  updateChat: (id, patch) =>
    set((s) => {
      const chats = s.chats.map((c) => (c.id === id ? { ...c, ...patch } : c));
      persist(chats, s.activeChatId);
      return { chats };
    }),
  deleteChat: (chatId) => {
    api.forgetChat(chatId).catch((e) => console.error("Память чата не удалена:", e));
    set((s) => {
      const chats = s.chats.filter((c) => c.id !== chatId);
      const activeChatId =
        s.activeChatId === chatId ? chats[0]?.id ?? null : s.activeChatId;
      persist(chats, activeChatId);
      return { chats, activeChatId };
    });
  },
  exportChat: (chatId) => {
    const chat = get().chats.find((c) => c.id === chatId);
    if (!chat) return "";
    return JSON.stringify(chat, null, 2);
  },
  setActiveGeneration: (chatId) => set({ activeGenerationChatId: chatId }),
  addMessage: (chatId, msg) =>
    set((s) => {
      const full: ChatMessage = {
        ...msg,
        id: msg.id ?? `msg-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
      };
      const chats = s.chats.map((c) =>
        c.id === chatId ? { ...c, messages: [...c.messages, full] } : c
      );
      persist(chats, s.activeChatId);
      return { chats };
    }),
  appendStreamDelta: (chatId, delta) =>
    set((s) => {
      const chats = s.chats.map((c) => {
        if (c.id !== chatId) return c;
        const messages = [...c.messages];
        for (let i = messages.length - 1; i >= 0; i--) {
          if (messages[i].role === "assistant" && messages[i].streaming) {
            const combined = (messages[i].raw ?? "") + delta;
            const split = splitThinkingStream(combined);
            messages[i] = {
              ...messages[i],
              raw: combined,
              content: split.content,
              thinking: split.thinking ?? messages[i].thinking,
            };
            break;
          }
        }
        return { ...c, messages };
      });
      persistSoon();
      return { chats };
    }),
  closeOrphanStreamMessages: (chatId) =>
    set((s) => {
      const chats = s.chats.map((c) => {
        if (c.id !== chatId) return c;
        let changed = false;
        const messages = c.messages.map((m) => {
          if (m.role === "assistant" && m.streaming) {
            changed = true;
            return {
              ...m,
              streaming: false,
              cancelled: !m.content?.trim(),
            };
          }
          return m;
        });
        return changed ? { ...c, messages } : c;
      });
      persist(chats, s.activeChatId);
      return { chats };
    }),
  finalizeStreamMessage: (chatId, patch) =>
    set((s) => {
      const chats = s.chats.map((c) => {
        if (c.id !== chatId) return c;
        const messages = [...c.messages];
        let updated = false;
        const applyPatch = (idx: number) => {
          const prev = messages[idx];
          // При ошибке уже показанный текст остаётся, а причина дописывается ниже.
          const split = splitThinkingStream(patch.content?.trim() ? patch.content : prev.content);
          const text = split.content;
          messages[idx] = {
            ...prev,
            streaming: false,
            raw: undefined,
            content: [text, patch.error].filter(Boolean).join("\n\n"),
            error: Boolean(patch.error),
            thinking: split.thinking ?? prev.thinking,
            tokens: patch.completionTokens ?? patch.tokens ?? prev.tokens,
            promptTokens: patch.promptTokens ?? prev.promptTokens,
            completionTokens: patch.completionTokens ?? patch.tokens ?? prev.completionTokens,
            latencyMs: patch.latencyMs ?? prev.latencyMs,
            cancelled: patch.cancelled ?? prev.cancelled,
            meta: {
              ...prev.meta,
              ...patch.meta,
              ...(patch.cancelled ? { stopped: true } : {}),
            },
          };
          updated = true;
        };
        for (let i = messages.length - 1; i >= 0; i--) {
          if (messages[i].role === "assistant" && messages[i].streaming) {
            applyPatch(i);
            break;
          }
        }
        if (!updated && patch.content?.trim()) {
          for (let i = messages.length - 1; i >= 0; i--) {
            if (messages[i].role === "assistant" && !messages[i].content?.trim()) {
              applyPatch(i);
              break;
            }
          }
        }
        return { ...c, messages };
      });
      persist(chats, s.activeChatId);
      return { chats };
    }),
  pushMonitorEvent: (e) =>
    set((s) => ({ monitorEvents: [e, ...s.monitorEvents].slice(0, 200) })),
  appendAgentStreamDelta: (taskId, agentId, agentName, delta) =>
    set((s) => {
      const idx = s.monitorEvents.findIndex(
        (e) => e.taskId === taskId && e.agentId === agentId && e.streaming
      );
      if (idx >= 0) {
        const events = [...s.monitorEvents];
        events[idx] = {
          ...events[idx],
          message: events[idx].message + delta,
        };
        return { monitorEvents: events };
      }
      return {
        monitorEvents: [
          {
            id: `stream-${taskId}-${agentId}-${Date.now()}`,
            timestamp: new Date().toISOString(),
            type: "agent",
            agentName,
            agentId,
            taskId,
            message: delta,
            round: s.monitorEvents.find((e) => e.taskId === taskId)?.round,
            status: "running" as const,
            streaming: true,
          },
          ...s.monitorEvents,
        ].slice(0, 200),
      };
    }),
  finalizeAgentStream: (taskId, agentId) =>
    set((s) => ({
      // Полный ответ приходит отдельным событием, поэтому черновик агента убирается.
      monitorEvents: s.monitorEvents
        .filter((e) => !(agentId && e.taskId === taskId && e.agentId === agentId && e.streaming))
        .map((e) =>
          e.taskId === taskId && (!agentId || e.agentId === agentId) && e.status === "running"
            ? { ...e, streaming: false, status: "ok" as const }
            : e
        ),
    })),
  clearMonitor: () => set({ monitorEvents: [] }),
  setActiveAgentTask: (task) => set({ activeAgentTask: task }),
}));
