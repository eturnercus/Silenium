import type { AgentGroup, AgentMember } from "../api/tauri";
import { AGENT_ROLES } from "./agents";
import { roleDefaultPrompt } from "./rolePrompts";

export function defaultMember(partial: Partial<AgentMember> & Pick<AgentMember, "id" | "name" | "role">): AgentMember {
  return {
    modelId: "default",
    permissions: {
      internet: false,
      screen: false,
      stm: true,
      ltm: true,
      canDelegate: false,
      files: false,
      tools: true,
      veto: false,
    },
    resources: {
      ramLimitMb: 8192,
      maxTokens: 2048,
      temperature: 0.7,
      executionOrder: 0,
    },
    tools: ["memory_query", "calculator"],
    skills: [],
    trigger: "always",
    triggerKeyword: "",
    systemPrompt: "",
    systemPromptCustomized: false,
    ...partial,
  };
}

export function createDefaultAgentGroup(lang: "ru" | "en"): AgentGroup {
  const roleName = (id: string) => AGENT_ROLES.find((r) => r.id === id)?.[lang] ?? id;
  return {
    id: "default-team",
    name: lang === "ru" ? "Исследовательская команда" : "Research team",
    enabled: true,
    orchestrationMode: "hierarchical",
    members: [
      defaultMember({
        id: "leader",
        name: roleName("leader"),
        role: "leader",
        permissions: {
          internet: false, screen: false,
          stm: true, ltm: true, canDelegate: true, files: true, tools: true,
          veto: true,
        },
        tools: ["delegate", "memory_query"],
        systemPrompt: roleDefaultPrompt("leader", lang),
        resources: { ramLimitMb: 8192, maxTokens: 3072, temperature: 0.5, executionOrder: 0 },
      }),
      defaultMember({
        id: "summarizer",
        name: roleName("summarizer"),
        role: "summarizer",
        permissions: {
          internet: false, screen: false,
          stm: true, ltm: true, canDelegate: false, files: false, tools: true,
          veto: false,
        },
        tools: ["memory_query"],
        systemPrompt: roleDefaultPrompt("summarizer", lang),
        resources: { ramLimitMb: 8192, maxTokens: 4096, temperature: 0.4, executionOrder: 3 },
      }),
      defaultMember({
        id: "researcher",
        name: roleName("researcher"),
        role: "researcher",
        permissions: {
          internet: true, screen: false,
          stm: true, ltm: true, canDelegate: false, files: true, tools: true,
          veto: false,
        },
        tools: ["web_search", "memory_query", "file_read"],
        systemPrompt: roleDefaultPrompt("researcher", lang),
        resources: { ramLimitMb: 8192, maxTokens: 3072, temperature: 0.6, executionOrder: 1 },
      }),
      defaultMember({
        id: "programmer",
        name: roleName("programmer"),
        role: "programmer",
        permissions: {
          internet: false, screen: false,
          stm: true, ltm: true, canDelegate: false, files: true, tools: true,
          veto: false,
        },
        tools: ["file_read", "file_write", "json_parse", "regex"],
        systemPrompt: roleDefaultPrompt("programmer", lang),
        resources: { ramLimitMb: 8192, maxTokens: 4096, temperature: 0.3, executionOrder: 2 },
      }),
    ],
    maxRounds: 2,
    consensusThreshold: 0.75,
    conflictMode: "consensus",
    timeoutSec: 600,
    feedbackLoops: false,
    taskDecomposition: true,
  };
}
