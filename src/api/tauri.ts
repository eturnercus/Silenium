import { invoke } from "@tauri-apps/api/core";
import {
  browserGetSettings,
  browserListModels,
  browserSendChat,
  browserUpdateSettings,
  isTauri,
} from "./browserFallback";

export interface AppSettings {
  language: string;
  firstRunCompleted: boolean;
  onboardingStep: number;
  system: Record<string, unknown>;
  network: Record<string, unknown>;
  memory: Record<string, unknown>;
  inference: Record<string, unknown>;
  devices: Record<string, unknown>;
  ui: Record<string, unknown>;
  advanced: Record<string, unknown>;
  innovation: Record<string, unknown>;
  skills: Record<string, unknown>;
  security: Record<string, unknown>;
  globalMessageInjection: Record<string, unknown>;
  agentGroups: AgentGroup[];
}

export interface AgentGroup {
  id: string;
  name: string;
  enabled: boolean;
  orchestrationMode: string;
  members: AgentMember[];
  maxRounds: number;
  consensusThreshold: number;
  conflictMode: string;
  timeoutSec: number;
  feedbackLoops: boolean;
  taskDecomposition: boolean;
}

export interface AgentPermissions {
  internet: boolean;
  screen: boolean;
  stm: boolean;
  ltm: boolean;
  canDelegate: boolean;
  files: boolean;
  tools: boolean;
  veto: boolean;
}

export interface AgentMember {
  id: string;
  name: string;
  role: string;
  modelId: string;
  permissions: AgentPermissions;
  resources: {
    ramLimitMb: number;
    maxTokens: number;
    temperature: number;
    executionOrder: number;
  };
  tools: string[];
  /** Номера подключённых скилов. */
  skills: string[];
  trigger: string;
  triggerKeyword: string;
  systemPrompt: string;
  systemPromptCustomized: boolean;
}

export interface Skill {
  id: string;
  name: string;
  description: string;
  instructions: string;
  files: string[];
  truncated: boolean;
  byModel?: boolean;
}

export interface MoeInfo {
  isMoe: boolean;
  architecture: string;
  expertCount?: number;
  activeExperts?: number;
  activeRatio?: number;
  hintRu: string;
  hintEn: string;
  family?: string;
}

export interface ModelInfo {
  id: string;
  name: string;
  path?: string;
  format: string;
  source: string;
  loaded: boolean;
  sizeBytes?: number;
  verified?: boolean;
  moe?: MoeInfo;
}

export interface DownloadResult {
  model: ModelInfo;
  message: string;
  bytesDownloaded: number;
}

export interface LlamaRuntimeStatus {
  embeddedAvailable: boolean;
  cliPath?: string;
  cliReady: boolean;
  version?: string;
  activeEngine: string;
  message: string;
}

export interface HistoryMessage {
  role: string;
  content: string;
}

export interface ChatResponse {
  content: string;
  promptTokens: number;
  completionTokens: number;
  latencyMs: number;
  memoryRecalled: number;
  injectionApplied: boolean;
  modelId: string;
  maxTokensLimit: number;
  cancelled: boolean;
  /** Скилы, подключённые к ответу без участия пользователя. */
  skillsUsed?: string[];
  /** Скил, который записала модель. */
  skillSaved?: string | null;
  webSearches?: number;
}

export interface ChatOverrides {
  allowInternet: boolean;
  stmEnabled: boolean;
  ltmEnabled: boolean;
  screenEnabled: boolean;
  filesEnabled: boolean;
  toolsEnabled: boolean;
  ramLimitMb: number;
  workspacePath?: string;
  memoryAccess: string;
  skills: string[];
}

export const api = {
  getSettings: () =>
    isTauri() ? invoke<AppSettings>("get_settings") : Promise.resolve(browserGetSettings()),
  updateSettings: (settings: AppSettings) =>
    isTauri()
      ? invoke<void>("update_settings", { settings })
      : Promise.resolve(browserUpdateSettings(settings)),
  resetSettings: () => invoke<AppSettings>("reset_settings_cmd"),
  syncChatOverrides: (chatId: string, overrides: ChatOverrides) =>
    invoke<void>("sync_chat_overrides", { chatId, overrides }),
  forgetChat: (chatId: string) =>
    isTauri() ? invoke<void>("forget_chat", { chatId }) : Promise.resolve(),

  sendChat: (request: {
    chatId: string;
    modelId: string;
    message: string;
    systemPrompt?: string;
    temperature?: number;
    maxTokens?: number;
    attachments: { name: string; mimeType: string; sizeBytes: number; dataBase64?: string }[];
    history: HistoryMessage[];
  }) =>
    isTauri()
      ? invoke<ChatResponse>("send_chat", { request })
      : Promise.resolve(browserSendChat(request.message)),
  stopChat: (chatId: string) => invoke<void>("stop_chat", { chatId }),

  runAgentTeam: (p: {
    groupId: string;
    prompt: string;
    chatId?: string;
    modelId?: string;
    history?: HistoryMessage[];
  }) => invoke<AgentTask>("run_agent_team", p),
  stopAgentTeam: (taskId?: string) => invoke<void>("stop_agent_team", { taskId }),
  stopAgentMember: (taskId: string, agentId: string) =>
    invoke<void>("stop_agent_member", { taskId, agentId }),

  listSkills: () => (isTauri() ? invoke<Skill[]>("list_skills") : Promise.resolve<Skill[]>([])),
  saveSkill: (s: { id?: string; name: string; description: string; instructions: string }) =>
    invoke<Skill>("save_skill", { id: s.id, name: s.name, description: s.description, instructions: s.instructions }),
  importSkill: (path: string) => invoke<Skill>("import_skill", { path }),
  deleteSkill: (id: string) => invoke<void>("delete_skill", { id }),

  getDesktopAgentState: () => invoke<DesktopAgentSnapshot>("get_desktop_agent_state"),
  browserNavigateInApp: (url: string) => invoke<void>("browser_navigate_in_app", { url }),
  browserSearchInApp: (query: string) => invoke<void>("browser_search_in_app", { query }),
  browserClickInApp: (linkIndex: number) => invoke<void>("browser_click_in_app", { linkIndex }),
  setAgentWebviewLive: (enabled: boolean) => invoke<void>("set_agent_webview_live", { enabled }),
  showAgentWebview: () => invoke<void>("show_agent_webview"),

  webSearch: (query: string) => invoke<string>("web_search", { query }),
  getNetworkLogs: () => invoke<NetworkLog[]>("get_network_logs"),
  getAuditLogs: (maxLines?: number) => invoke<string[]>("get_audit_logs", { maxLines }),

  getMemoryStm: (chatId: string) => invoke<StmEntry[]>("get_memory_stm", { chatId }),
  getMemoryLtm: (chatId?: string) => invoke<LtmEntry[]>("get_memory_ltm", { chatId }),
  transferMemory: (entryIds: string[], toChat: string) =>
    invoke<{ moved: number }>("transfer_memory", { entryIds, toChat }),
  consolidateMemory: (chatId: string, modelId: string) =>
    invoke<LtmEntry | null>("consolidate_memory", { chatId, modelId }),

  listModels: () =>
    isTauri() ? invoke<ModelInfo[]>("list_models") : Promise.resolve(browserListModels()),
  scanLocalModels: () => invoke<ModelInfo[]>("scan_local_models"),
  loadModel: (path: string) => invoke<ModelInfo>("load_model", { path }),
  verifyModel: (modelId: string) => invoke<boolean>("verify_model", { modelId }),
  getModelsDirectory: () =>
    isTauri() ? invoke<string>("get_models_directory") : Promise.resolve("—"),
  searchHuggingfaceModels: (query: string, limit?: number) =>
    invoke<{ id: string; downloads?: number; tags: string[] }[]>("search_huggingface_models", {
      query,
      limit,
    }),
  downloadHuggingfaceModel: (repo: string) =>
    invoke<DownloadResult>("download_huggingface_model", { repo }),
  downloadStarterModel: () => invoke<DownloadResult>("download_starter_model"),
  getLlamaRuntimeStatus: () => invoke<LlamaRuntimeStatus>("get_llama_runtime_status"),
  ensureLlamaRuntime: (force: boolean) =>
    invoke<LlamaRuntimeStatus>("ensure_llama_runtime", { force }),

  getDeviceStatus: () => invoke<DeviceStatus>("get_device_status"),
  captureScreen: (ocr: boolean) => invoke<CaptureResult>("capture_screen", { ocr }),
  captureAudio: (transcribe: boolean) => invoke<CaptureResult>("capture_audio", { transcribe }),
  captureCamera: () => invoke<CaptureResult>("capture_camera"),
  getSystemInfo: () =>
    invoke<{ ramLimitMb: number; platform: string; arch: string; version: string }>(
      "get_system_info"
    ),
};

export interface NetworkLog {
  id: string;
  url: string;
  method: string;
  status?: number;
  blocked: boolean;
  blockReason?: string;
  responsePreview: string;
  durationMs: number;
  timestamp: string;
  agentId?: string;
  chatId?: string;
}

export interface StmEntry {
  role: string;
  content: string;
  tokens: number;
  timestamp: string;
}

export interface LtmEntry {
  id: string;
  content: string;
  memoryType: string;
  importance: number;
  transferable: boolean;
  chatId: string;
}

export interface AgentTask {
  id: string;
  status: string;
  prompt: string;
  finalResponse: string;
  rounds: {
    roundNumber: number;
    messages: {
      agentId: string;
      agentName: string;
      role: string;
      content: string;
      usedInternet: boolean;
      toolsUsed: string[];
      failed: boolean;
    }[];
  }[];
}

export interface DeviceStatus {
  cameraAvailable: boolean;
  microphoneAvailable: boolean;
  screenCaptureAvailable: boolean;
  ocrAvailable: boolean;
  sttAvailable: boolean;
  nativeMedia: boolean;
}

export interface CaptureResult {
  success: boolean;
  message: string;
  dataBase64?: string;
  mimeType?: string;
  text?: string;
}

export interface AgentWebViewState {
  liveEnabled: boolean;
}

export interface VirtualMouseState {
  x: number;
  y: number;
  visible: boolean;
  clicking: boolean;
  label: string;
}

export interface BrowserLink {
  index: number;
  text: string;
  href: string;
}

export interface AgentBrowserState {
  url: string;
  title: string;
  htmlSrcdoc: string;
  status: string;
  message: string;
  links: BrowserLink[];
}

export interface DesktopAgentSnapshot {
  virtualMouse: VirtualMouseState;
  browser: AgentBrowserState;
  webview: AgentWebViewState;
}

/** На телефоне программа видит только свою папку, поэтому выбора файлов и папок с диска там нет. */
export const isAndroid = () => /Android/.test(navigator.userAgent);
