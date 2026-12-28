use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

// Все разделы помечены `serde(default)`: файл от старой версии дополняется значениями
// по умолчанию, а удалённые из программы поля пропускаются.

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub language: String,
    pub first_run_completed: bool,
    pub onboarding_step: u32,
    pub system: SystemSettings,
    pub network: NetworkSettings,
    pub memory: MemorySettings,
    pub inference: InferenceSettings,
    pub devices: DeviceSettings,
    pub ui: UiSettings,
    pub advanced: AdvancedSettings,
    pub global_message_injection: GlobalMessageInjection,
    pub innovation: InnovationSettings,
    pub skills: SkillSettings,
    pub security: SecuritySettings,
    pub per_chat_overrides: HashMap<String, ChatOverride>,
    pub agent_groups: Vec<AgentGroupConfig>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: "ru".into(),
            first_run_completed: false,
            onboarding_step: 0,
            system: SystemSettings::default(),
            network: NetworkSettings::default(),
            memory: MemorySettings::default(),
            inference: InferenceSettings::default(),
            devices: DeviceSettings::default(),
            ui: UiSettings::default(),
            advanced: AdvancedSettings::default(),
            global_message_injection: GlobalMessageInjection::default(),
            innovation: InnovationSettings::default(),
            skills: SkillSettings::default(),
            security: SecuritySettings::default(),
            per_chat_overrides: HashMap::new(),
            agent_groups: Vec::new(),
        }
    }
}

/// Что модель делает со скилами без участия пользователя.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillSettings {
    /// Сама открывает подходящий скил.
    pub auto_use: bool,
    /// Сама пишет новые скилы.
    pub model_authoring: bool,
}

impl Default for SkillSettings {
    fn default() -> Self {
        Self { auto_use: true, model_authoring: true }
    }
}

/// Поведение ответов в чате.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InnovationSettings {
    pub emotion_mirror: bool,
    pub meta_cognition_loop: bool,
    pub meta_cognition_interval: u32,
    pub echo_chamber_breaker: bool,
    pub neural_whisper_mode: bool,
    pub whisper_token_budget: u32,
}

impl Default for InnovationSettings {
    fn default() -> Self {
        Self {
            emotion_mirror: false,
            meta_cognition_loop: false,
            meta_cognition_interval: 10,
            echo_chamber_breaker: true,
            neural_whisper_mode: false,
            whisper_token_budget: 64,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecuritySettings {
    pub encrypt_settings: bool,
    pub encrypt_memory_at_rest: bool,
    pub audit_log_enabled: bool,
    pub audit_log_retention_days: u32,
    pub model_integrity_verify: bool,
    /// Обезвреживать команды модели в тексте страниц, файлов и результатов поиска.
    pub prompt_injection_shield: bool,
    /// Не давать агентам отправлять ключи в адресах и маскировать ключи в журнале.
    pub data_exfiltration_guard: bool,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            encrypt_settings: false,
            encrypt_memory_at_rest: false,
            audit_log_enabled: true,
            audit_log_retention_days: 30,
            model_integrity_verify: true,
            prompt_injection_shield: true,
            data_exfiltration_guard: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SystemSettings {
    pub ram_limit_mb: u64,
    pub gpu_layers: u32,
    pub compute_device: String,
    pub gpu_memory_mb: u64,
    pub vram_reserve_mb: u64,
    pub thread_count: u32,
    pub batch_size: u32,
    pub mmap_enabled: bool,
    pub mlock_enabled: bool,
    pub kv_offload: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get() as u32);
        Self {
            ram_limit_mb: 8192,
            gpu_layers: 0,
            compute_device: "auto".into(),
            gpu_memory_mb: 4096,
            vram_reserve_mb: 512,
            thread_count: cores.saturating_sub(1).clamp(2, 8),
            batch_size: 512,
            mmap_enabled: true,
            mlock_enabled: false,
            kv_offload: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkSettings {
    /// `full` — сети нет, `api_only` — только белый список, `none` — без ограничений по адресам.
    pub isolation_mode: String,
    pub allow_internet: bool,
    pub api_only_endpoints: Vec<String>,
    pub proxy_url: String,
    pub tor_enabled: bool,
    pub request_timeout_sec: u32,
    pub rate_limit_rpm: u32,
    pub block_private_ips: bool,
    pub user_agent: String,
    pub huggingface_mirror: String,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            isolation_mode: "api_only".into(),
            allow_internet: false,
            api_only_endpoints: vec![
                "https://api.duckduckgo.com".into(),
                "https://html.duckduckgo.com".into(),
                "https://wttr.in".into(),
                "https://ru.wikipedia.org".into(),
                "https://en.wikipedia.org".into(),
            ],
            proxy_url: String::new(),
            tor_enabled: false,
            request_timeout_sec: 30,
            rate_limit_rpm: 60,
            block_private_ips: true,
            user_agent: "Silenium/1.0".into(),
            huggingface_mirror: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemorySettings {
    pub stm_enabled: bool,
    pub stm_max_tokens: u32,
    pub stm_max_messages: u32,
    /// 0 — не забывать по времени.
    pub stm_ttl_minutes: u32,
    pub ltm_enabled: bool,
    pub ltm_max_entries: u32,
    pub auto_consolidate: bool,
    pub consolidate_threshold: u32,
    pub cross_chat_transfer: bool,
    pub cross_model_transfer: bool,
    pub recall_top_k: u32,
    pub decay_rate: f32,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            stm_enabled: true,
            stm_max_tokens: 4096,
            stm_max_messages: 50,
            stm_ttl_minutes: 0,
            ltm_enabled: true,
            ltm_max_entries: 10_000,
            auto_consolidate: true,
            consolidate_threshold: 50,
            cross_chat_transfer: true,
            cross_model_transfer: false,
            recall_top_k: 5,
            decay_rate: 0.01,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InferenceSettings {
    /// `silenium_core` или `llama_cli`; второй движок остаётся запасным.
    pub gguf_runtime: String,
    pub context_length: u32,
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
    /// Отрицательное значение — случайное зерно.
    pub seed: i64,
    pub streaming: bool,
}

impl Default for InferenceSettings {
    fn default() -> Self {
        Self {
            gguf_runtime: "silenium_core".into(),
            context_length: 8192,
            temperature: 0.3,
            top_p: 0.9,
            top_k: 40,
            // Штраф запрещает повторять и точки со скобками: небольшая модель обрывает фразы.
            repeat_penalty: 1.0,
            seed: -1,
            streaming: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceSettings {
    pub camera_enabled: bool,
    pub microphone_enabled: bool,
    pub screen_capture_enabled: bool,
    pub max_attachment_mb: u64,
    pub ocr_on_images: bool,
    pub transcribe_audio: bool,
    pub browser_automation_enabled: bool,
    pub desktop_control_enabled: bool,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            camera_enabled: false,
            microphone_enabled: false,
            screen_capture_enabled: false,
            max_attachment_mb: 25,
            ocr_on_images: true,
            transcribe_audio: true,
            browser_automation_enabled: false,
            desktop_control_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiSettings {
    pub theme: String,
    pub font_size: u32,
    pub compact_mode: bool,
    pub show_token_counter: bool,
    pub animations_enabled: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            font_size: 14,
            compact_mode: false,
            show_token_counter: true,
            animations_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdvancedSettings {
    /// Применяется при запуске.
    pub log_level: String,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            log_level: "info".into(),
        }
    }
}

/// Вводные, которые добавляются к каждому сообщению.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GlobalMessageInjection {
    pub enabled: bool,
    pub system_prefix: String,
    pub user_suffix: String,
    pub hidden_context: String,
    pub inject_timestamp: bool,
    pub inject_locale: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatOverride {
    pub allow_internet: Option<bool>,
    pub stm_enabled: Option<bool>,
    pub ltm_enabled: Option<bool>,
    pub screen_enabled: Option<bool>,
    pub files_enabled: Option<bool>,
    pub tools_enabled: Option<bool>,
    pub ram_limit_mb: Option<u64>,
    pub workspace_path: Option<String>,
    pub memory_access: Option<String>,
    /// Скилы, подключённые к чату. Команда агентов в этом чате их тоже получает.
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentGroupConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub orchestration_mode: String,
    pub members: Vec<AgentMember>,
    pub max_rounds: u32,
    pub consensus_threshold: f32,
    pub conflict_mode: String,
    /// Предел времени на один ответ одного агента.
    pub timeout_sec: u32,
    pub feedback_loops: bool,
    pub task_decomposition: bool,
}

impl Default for AgentGroupConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            orchestration_mode: "sequential".into(),
            members: Vec::new(),
            max_rounds: 3,
            consensus_threshold: 0.5,
            conflict_mode: "consensus".into(),
            timeout_sec: 300,
            feedback_loops: false,
            task_decomposition: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentMember {
    pub id: String,
    pub name: String,
    pub role: String,
    pub model_id: String,
    pub permissions: AgentPermissions,
    pub resources: AgentResources,
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub trigger: String,
    pub trigger_keyword: String,
    pub system_prompt: String,
    pub system_prompt_customized: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentPermissions {
    pub internet: bool,
    pub screen: bool,
    pub stm: bool,
    pub ltm: bool,
    pub can_delegate: bool,
    pub files: bool,
    pub tools: bool,
    pub veto: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentResources {
    pub ram_limit_mb: u64,
    pub max_tokens: u32,
    pub temperature: f32,
    pub execution_order: u32,
}

impl Default for AgentResources {
    fn default() -> Self {
        Self {
            ram_limit_mb: 4096,
            max_tokens: 1024,
            temperature: 0.3,
            execution_order: 0,
        }
    }
}

fn settings_path() -> PathBuf {
    crate::app_paths::app_data_dir().join("settings.json")
}

fn migrate_settings(mut settings: AppSettings) -> AppSettings {
    // Старая запись по ошибке разрешала любой адрес; моделям белый список не нужен.
    settings
        .network
        .api_only_endpoints
        .retain(|e| e != "https://*.huggingface.co");
    crate::network::ensure_ddg_api_whitelist(&mut settings.network.api_only_endpoints);
    settings
}

pub fn load_settings() -> AppSettings {
    load_from(&settings_path())
}

fn load_from(path: &Path) -> AppSettings {
    if !path.exists() {
        return AppSettings::default();
    }
    let parsed = fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|raw| crate::storage_crypto::decode_from_disk(&raw))
        .and_then(|json| serde_json::from_str(&json).map_err(|e| e.to_string()));
    match parsed {
        Ok(settings) => migrate_settings(settings),
        Err(e) => {
            tracing::error!("настройки не прочитаны, файл сохранён рядом: {e}");
            crate::app_paths::preserve_unreadable(path);
            AppSettings::default()
        }
    }
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    save_to(&settings_path(), settings)
}

fn save_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let data = crate::storage_crypto::encode_for_disk(&json, settings.security.encrypt_settings)?;
    crate::app_paths::write_atomic(path, data.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_file_keeps_known_values_and_gets_new_defaults() {
        let old = r#"{"language":"en","system":{"ramLimitMb":4096,"hugePages":true},
            "network":{"apiOnlyEndpoints":["https://*.huggingface.co","https://a.io"]},
            "performance":{"turboMode":true},
            "agentGroups":[{"id":"g","name":"G","members":[{"id":"m","permissions":{"internet":true}}]}]}"#;
        let s = migrate_settings(serde_json::from_str(old).unwrap());
        assert_eq!(s.language, "en");
        assert_eq!(s.system.ram_limit_mb, 4096);
        assert_eq!(s.system.batch_size, 512);
        assert!(s.agent_groups[0].enabled && s.agent_groups[0].members[0].permissions.internet);
        let list = &s.network.api_only_endpoints;
        assert!(list.contains(&"https://a.io".to_string()));
        assert!(!list.iter().any(|e| e.contains('*')));
    }

    #[test]
    fn encrypted_roundtrip_and_broken_file() {
        let dir = std::env::temp_dir().join(format!("silenium-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mut s = AppSettings::default();
        s.security.encrypt_settings = true;
        s.network.proxy_url = "http://proxy.local:1".into();
        save_to(&path, &s).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("proxy.local"));
        assert_eq!(load_from(&path).network.proxy_url, s.network.proxy_url);

        fs::write(&path, "{ не json").unwrap();
        assert_eq!(load_from(&path).language, "ru");
        assert!(fs::read_dir(&dir).unwrap().count() >= 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
