use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::gguf_runner::{
    generate_with_best_backend, is_legacy_stub, GenerateParams, GenerateResult, GgufRuntime,
};
use crate::memory::MemoryStore;
use crate::network::{download_client, download_file, WebLookupResult};
use crate::settings::AppSettings;
use crate::settings_engine as engine;
use crate::stream_sink::TokenSink;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub format: String,
    pub size_bytes: u64,
    pub loaded: bool,
    pub source: String,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moe: Option<crate::moe::MoeInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HfModelHit {
    pub id: String,
    pub downloads: Option<u64>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub model: ModelInfo,
    pub message: String,
    pub bytes_downloaded: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub chat_id: String,
    pub model_id: String,
    pub message: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Прошлые реплики чата: после перезапуска память процесса пуста.
    #[serde(default)]
    pub history: Vec<HistoryMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HistoryMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    pub name: String,
    pub mime_type: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub data_base64: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatResponse {
    pub content: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u64,
    pub memory_recalled: u32,
    pub injection_applied: bool,
    pub model_id: String,
    pub max_tokens_limit: u32,
    pub cancelled: bool,
}

/// Что меняется от запроса к запросу; остальное берётся из настроек.
pub struct GenerateOptions {
    pub max_tokens: u32,
    pub temperature: f32,
    pub repeat_penalty: f32,
    pub ram_limit_mb: u64,
}

pub struct InferenceEngine {
    models: RwLock<HashMap<String, ModelInfo>>,
    /// Одновременно работает одна генерация: вторая копия модели не влезла бы в память.
    gguf: Mutex<Option<GgufRuntime>>,
}

pub fn models_directory() -> PathBuf {
    let path = crate::app_paths::app_data_dir().join("models");
    fs::create_dir_all(&path).ok();
    path
}

fn external_list_path() -> PathBuf {
    crate::app_paths::app_data_dir().join("external-models.json")
}

fn sha_sidecar(model: &Path) -> PathBuf {
    let mut name = model.file_name().unwrap_or_default().to_os_string();
    name.push(".sha256");
    model.with_file_name(name)
}

fn is_gguf_name(path: &str) -> bool {
    path.to_lowercase().ends_with(".gguf")
}

fn has_gguf_magic(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == b"GGUF"
}

fn file_sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Имя репозитория вида `автор/модель`: оно попадает и в адрес, и в путь на диске.
fn check_repo(repo: &str) -> Result<&str, String> {
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    match repo.trim().split_once('/') {
        Some((a, b)) if ok(a) && ok(b) => Ok(repo.trim()),
        _ => Err("Укажите репозиторий в виде «автор/модель»".into()),
    }
}

/// Лучший файл репозитория: Q4_K_M — разумный баланс качества и размера.
fn pick_best_gguf(paths: &[String]) -> Option<&String> {
    let score = |p: &str| {
        let l = p.to_lowercase();
        [
            ("q4_k_m", 100),
            ("q5_k_m", 90),
            ("q4_0", 80),
            ("q4_k_s", 75),
            ("q8_0", 70),
            ("q6_k", 65),
            ("q5_0", 60),
            ("q3_k", 40),
            ("q2_k", 20),
            ("f16", 10),
            ("f32", 5),
        ]
        .iter()
        .find(|(k, _)| l.contains(k))
        .map_or(50, |(_, s)| *s)
    };
    paths
        .iter()
        .filter(|p| {
            let l = p.to_lowercase();
            // Части разрезанной модели по отдельности не запускаются.
            is_gguf_name(p) && !["mmproj", "imatrix", "-of-0"].iter().any(|x| l.contains(x))
        })
        .max_by_key(|p| score(p))
}

impl InferenceEngine {
    pub const STARTER_MODEL_REPO: &str = "bartowski/SmolLM2-360M-Instruct-GGUF";
    pub const STARTER_MODEL_ID: &str = "silenium-starter";

    pub fn new() -> Self {
        let gguf = GgufRuntime::new()
            .map_err(|e| tracing::info!("Silenium Core: {e}"))
            .ok();
        let engine = Self {
            models: RwLock::default(),
            gguf: Mutex::new(gguf),
        };
        engine.scan_directory();
        engine
    }

    fn starter_dir() -> PathBuf {
        models_directory().join(Self::STARTER_MODEL_REPO.replace('/', "--"))
    }

    fn describe_file(path: &Path) -> ModelInfo {
        let full = path.to_string_lossy().to_string();
        let starter = path.starts_with(Self::starter_dir());
        let mut info = ModelInfo {
            id: if starter {
                Self::STARTER_MODEL_ID.into()
            } else {
                format!("local-{}", full.replace(['/', '\\', ':'], "-"))
            },
            name: if starter {
                "Silenium Starter (SmolLM2-360M)".into()
            } else {
                path.file_stem().unwrap_or_default().to_string_lossy().into()
            },
            path: full,
            format: "gguf".into(),
            size_bytes: fs::metadata(path).map_or(0, |m| m.len()),
            loaded: true,
            source: "local".into(),
            verified: has_gguf_magic(path),
            moe: None,
        };
        crate::moe::attach_moe(&mut info);
        info
    }

    /// Перечитывает папку моделей и список файлов, добавленных из других мест.
    pub fn scan_directory(&self) -> Vec<ModelInfo> {
        let mut files = Self::external_models();
        let mut stack = vec![models_directory()];
        while let Some(dir) = stack.pop() {
            for path in fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    stack.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        let found: Vec<ModelInfo> = files
            .iter()
            .filter(|p| {
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                is_gguf_name(&name) && !name.contains("mmproj") && p.is_file()
            })
            .map(|p| Self::describe_file(p))
            .collect();
        *self.models.write() = found.iter().map(|m| (m.id.clone(), m.clone())).collect();
        found
    }

    fn external_models() -> Vec<PathBuf> {
        fs::read_to_string(external_list_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Подключает файл модели из любого места на диске.
    pub fn load_model(&self, path: &str) -> Result<ModelInfo, String> {
        let file = Path::new(path);
        if !is_gguf_name(path) {
            return Err("Поддерживаются только модели в формате .gguf".into());
        }
        if !file.is_file() {
            return Err(format!("Файл модели не найден: {path}"));
        }
        if !has_gguf_magic(file) {
            return Err("Это не модель GGUF: файл повреждён или скачан не полностью".into());
        }
        if !file.starts_with(models_directory()) {
            let mut list = Self::external_models();
            if !list.iter().any(|p| p == file) {
                list.push(file.to_path_buf());
                let json = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
                crate::app_paths::write_atomic(&external_list_path(), json.as_bytes())?;
            }
        }
        let info = Self::describe_file(file);
        self.models.write().insert(info.id.clone(), info.clone());
        Ok(info)
    }

    pub async fn download_huggingface(
        &self,
        settings: &AppSettings,
        repo: &str,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<DownloadResult, String> {
        let repo = check_repo(repo)?;
        let base = hf_base(settings);
        let client = download_client(settings)?;
        let files: Vec<serde_json::Value> = client
            .get(format!("{base}/api/models/{repo}/tree/main?recursive=1"))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Репозиторий недоступен: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Некорректный ответ Hugging Face: {e}"))?;
        let paths: Vec<String> = files
            .iter()
            .filter_map(|f| f["path"].as_str().map(str::to_string))
            .collect();
        let chosen = pick_best_gguf(&paths)
            .ok_or("В репозитории нет цельного файла .gguf — выберите GGUF-версию модели")?;
        let sha = files
            .iter()
            .find(|f| f["path"] == chosen.as_str())
            .and_then(|f| f["lfs"]["oid"].as_str());
        if settings.security.model_integrity_verify && sha.is_none() {
            return Err("Hugging Face не сообщил контрольную сумму файла — загрузка отменена".into());
        }

        let encoded: Vec<String> = chosen
            .split('/')
            .map(|p| urlencoding::encode(p).into_owned())
            .collect();
        let url = format!("{base}/{repo}/resolve/main/{}", encoded.join("/"));
        let dir = models_directory().join(repo.replace('/', "--"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file_name = Path::new(chosen).file_name().ok_or("неверное имя файла")?;
        let dest = dir.join(file_name);
        engine::audit_log(settings, "models", &format!("загрузка {repo}/{chosen}"));
        let bytes = download_file(&client, &url, &dest, sha, progress).await?;
        if !has_gguf_magic(&dest) {
            let _ = fs::remove_file(&dest);
            return Err("Скачанный файл не является моделью GGUF".into());
        }
        if let Some(sha) = sha {
            let _ = fs::write(sha_sidecar(&dest), sha);
        }
        self.scan_directory();
        Ok(DownloadResult {
            model: Self::describe_file(&dest),
            message: format!("{repo}: скачано {:.1} МБ", bytes as f64 / 1_048_576.0),
            bytes_downloaded: bytes,
        })
    }

    pub fn list_models(&self) -> Vec<ModelInfo> {
        let mut models = self.scan_directory();
        if !models.iter().any(|m| m.id == Self::STARTER_MODEL_ID) {
            models.push(ModelInfo {
                id: Self::STARTER_MODEL_ID.into(),
                name: "Silenium Starter (SmolLM2-360M)".into(),
                path: String::new(),
                format: "gguf".into(),
                size_bytes: 0,
                loaded: false,
                source: "builtin".into(),
                verified: false,
                moe: None,
            });
        }
        models.sort_by_key(|m| (m.id != Self::STARTER_MODEL_ID, m.name.to_lowercase()));
        models
    }

    /// Модель по идентификатору. Стартовую, если её нет, заменяет первая из установленных.
    pub fn resolve_model(&self, model_id: &str) -> Result<ModelInfo, String> {
        let models = self.models.read();
        if let Some(m) = models.get(model_id) {
            return Ok(m.clone());
        }
        if !matches!(model_id, "" | "default" | Self::STARTER_MODEL_ID) {
            return Err(format!("Модель «{model_id}» не найдена. Выберите другую в свойствах чата."));
        }
        models
            .get(Self::STARTER_MODEL_ID)
            .or_else(|| models.values().min_by_key(|m| m.name.to_lowercase()))
            .cloned()
            .ok_or_else(|| {
                "Нет ни одной модели. Скачайте Silenium Starter в разделе «Модели» \
                 или добавьте свой файл .gguf."
                    .into()
            })
    }

    /// Проверяет заголовок файла и, если при загрузке сохранена сумма, весь файл.
    pub fn verify_model(&self, model_id: &str) -> Result<bool, String> {
        let model = self.resolve_model(model_id)?;
        let path = Path::new(&model.path);
        if !has_gguf_magic(path) {
            return Ok(false);
        }
        match fs::read_to_string(sha_sidecar(path)) {
            Ok(expected) => Ok(file_sha256(path)?.eq_ignore_ascii_case(expected.trim())),
            Err(_) => Ok(true),
        }
    }

    pub async fn search_huggingface(
        &self,
        settings: &AppSettings,
        query: &str,
        limit: u32,
    ) -> Result<Vec<HfModelHit>, String> {
        let url = format!(
            "{}/api/models?search={}&filter=gguf&limit={}&sort=downloads",
            hf_base(settings),
            urlencoding::encode(query.trim()),
            limit.clamp(1, 50)
        );
        let raw: Vec<serde_json::Value> = download_client(settings)?
            .get(&url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Поиск недоступен: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Некорректный ответ поиска: {e}"))?;
        Ok(raw
            .iter()
            .filter_map(|v| {
                Some(HfModelHit {
                    id: v["id"].as_str()?.to_string(),
                    downloads: v["downloads"].as_u64(),
                    tags: v["tags"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t.as_str().map(str::to_string))
                        .collect(),
                })
            })
            .collect())
    }

    /// Общая точка генерации для чата и агентов.
    pub fn generate(
        &self,
        settings: &AppSettings,
        model: &ModelInfo,
        messages: Vec<(String, String)>,
        opts: &GenerateOptions,
        stream: Option<&mut dyn TokenSink>,
        cancel: Option<&AtomicBool>,
    ) -> Result<GenerateResult, String> {
        let sys = &settings.system;
        let params = GenerateParams {
            model_path: model.path.clone(),
            messages,
            temperature: opts.temperature.clamp(0.0, 2.0),
            max_tokens: engine::effective_max_tokens(settings, opts.max_tokens),
            top_p: settings.inference.top_p,
            top_k: settings.inference.top_k,
            repeat_penalty: opts.repeat_penalty,
            seed: settings.inference.seed,
            n_ctx: settings.inference.context_length,
            batch_size: sys.batch_size,
            threads: sys.thread_count.max(1),
            gpu_layers: sys.gpu_layers,
            compute_device: sys.compute_device.clone(),
            gpu_memory_mb: sys.gpu_memory_mb,
            vram_reserve_mb: sys.vram_reserve_mb,
            ram_limit_mb: opts.ram_limit_mb,
            mmap_enabled: sys.mmap_enabled,
            mlock_enabled: sys.mlock_enabled,
            kv_offload: sys.kv_offload,
            model_size_bytes: model.size_bytes,
            prefer_cli: engine::prefers_cli(settings),
        };
        // Очередь к модели тоже можно прервать кнопкой «Стоп».
        let runtime = loop {
            if cancel.is_some_and(|f| f.load(Ordering::SeqCst)) {
                return Ok(GenerateResult {
                    text: String::new(),
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    cancelled: true,
                });
            }
            if let Some(guard) = self.gguf.try_lock_for(Duration::from_millis(100)) {
                break guard;
            }
        };
        generate_with_best_backend(runtime.as_ref(), params, stream, cancel)
    }

    pub fn chat(
        &self,
        settings: &AppSettings,
        memory: &MemoryStore,
        request: &ChatRequest,
        web: Option<&WebLookupResult>,
        stream: Option<&mut dyn TokenSink>,
        cancel: Option<&AtomicBool>,
    ) -> Result<ChatResponse, String> {
        let start = Instant::now();
        let chat_id = request.chat_id.as_str();
        let model = self.resolve_model(&request.model_id)?;
        engine::audit_log(settings, "chat", &format!("chat_id={chat_id} model={}", model.id));

        let stm_on = engine::stm_enabled(settings, Some(chat_id));
        let ltm_on = engine::ltm_enabled(settings, Some(chat_id));
        let stm_limit = settings.memory.stm_max_tokens;

        let history = if stm_on {
            let past: Vec<(String, String)> = request
                .history
                .iter()
                .filter(|m| matches!(m.role.as_str(), "user" | "assistant"))
                .map(|m| (m.role.clone(), m.content.clone()))
                .collect();
            memory.expire_stm(chat_id, settings.memory.stm_ttl_minutes);
            if settings.memory.stm_ttl_minutes == 0 {
                memory.seed_stm(chat_id, &past, stm_limit);
            }
            engine::filter_stm(settings, memory.get_stm(chat_id))
        } else {
            Vec::new()
        };

        let mut recalled = if ltm_on {
            engine::recall_ltm(memory, settings, chat_id, &request.message, &model.id)
        } else {
            Vec::new()
        };
        // То, что уже видно в диалоге, повторять незачем.
        recalled.retain(|e| !history.iter().any(|h| h.content.contains(&e.content)));

        let turn = history.len() as u32 / 2 + 1;
        let system = engine::build_system_prompt(
            settings,
            request.system_prompt.as_deref(),
            &recalled,
            &crate::skills::active(
                &crate::skills::root(),
                &engine::chat_skills(settings, Some(chat_id)),
            ),
            &request.message,
            turn,
        );
        let with_files = format!(
            "{}{}",
            request.message,
            crate::attachments::describe(settings, &request.attachments)
        );
        let mut user_turn = match web {
            Some(w) => crate::network::inject_web_lookup_into_message(&with_files, w),
            None => with_files.clone(),
        };
        user_turn = engine::append_user_suffix(settings, user_turn);

        let repeating = engine::is_repeating(settings, &history);
        if repeating {
            user_turn.push_str(if settings.language == "en" {
                "\n[Do not repeat your previous reply.]"
            } else {
                "\n[Не повторяй предыдущий ответ.]"
            });
        }

        let mut messages = vec![("system".to_string(), system)];
        messages.extend(
            history
                .into_iter()
                .filter(|e| !is_legacy_stub(&e.content))
                .map(|e| (e.role, e.content)),
        );
        messages.push(("user".into(), user_turn));

        let penalty = settings.inference.repeat_penalty;
        let opts = GenerateOptions {
            max_tokens: request.max_tokens.unwrap_or(512),
            temperature: request.temperature.unwrap_or(settings.inference.temperature),
            repeat_penalty: if repeating { (penalty * 1.2).min(2.0) } else { penalty },
            ram_limit_mb: engine::chat_override(settings, Some(chat_id))
                .and_then(|o| o.ram_limit_mb)
                .unwrap_or(settings.system.ram_limit_mb),
        };
        let result = self
            .generate(settings, &model, messages, &opts, stream, cancel)
            .map_err(|e| format!("{}: {e}", model.name))?;

        // Память меняется только после настоящего ответа: ошибки в неё не попадают.
        if stm_on && !result.text.is_empty() {
            memory.add_stm(chat_id, "user", &with_files, stm_limit);
            memory.add_stm(chat_id, "assistant", &result.text, stm_limit);
        }
        if ltm_on && !result.cancelled && request.message.split_whitespace().count() >= 3 {
            memory.add_ltm(
                chat_id,
                &model.id,
                &request.message.chars().take(2000).collect::<String>(),
                0.5,
                vec!["conversation".into()],
                true,
                None,
            );
        }
        if stm_on {
            engine::maybe_consolidate(memory, settings, chat_id, &model.id);
        }

        let latency_ms = start.elapsed().as_millis() as u64;
        tracing::info!(model = %model.name, latency_ms, tokens = result.completion_tokens, "chat");
        Ok(ChatResponse {
            content: result.text,
            prompt_tokens: result.prompt_tokens,
            completion_tokens: result.completion_tokens,
            latency_ms,
            memory_recalled: recalled.len() as u32,
            injection_applied: settings.global_message_injection.enabled,
            model_id: model.id,
            max_tokens_limit: engine::effective_max_tokens(settings, opts.max_tokens),
            cancelled: result.cancelled,
        })
    }
}

fn hf_base(settings: &AppSettings) -> String {
    let mirror = settings.network.huggingface_mirror.trim().trim_end_matches('/');
    if mirror.is_empty() {
        "https://huggingface.co".into()
    } else {
        mirror.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_name_cannot_leave_models_folder() {
        assert!(check_repo("bartowski/SmolLM2-360M-Instruct-GGUF").is_ok());
        for bad in ["model", "../x", "a/..", "a/b/c", "a/b?x", "a/b c", "/b", "a\\b/c"] {
            assert!(check_repo(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn picks_whole_balanced_model() {
        let files: Vec<String> = [
            "README.md",
            "m-f16.gguf",
            "m-Q4_K_M-00001-of-00002.gguf",
            "mmproj-Q4_K_M.gguf",
            "m-Q8_0.gguf",
            "m-Q5_K_M.gguf",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick_best_gguf(&files).unwrap(), "m-Q5_K_M.gguf");
        assert!(pick_best_gguf(&files[..1]).is_none());
    }

    #[test]
    fn unknown_model_is_an_error_not_an_answer() {
        let engine = InferenceEngine {
            models: RwLock::default(),
            gguf: Mutex::new(None),
        };
        assert!(engine.resolve_model("local-x").is_err());
        assert!(engine.resolve_model("silenium-starter").unwrap_err().contains("Скачайте"));
    }

    // Проверки ниже ходят в интернет и пишут в папку данных. Перед запуском
    // задайте SILENIUM_DATA_DIR, чтобы не трогать настоящую.

    #[tokio::test]
    #[ignore = "нужен интернет"]
    async fn live_search_huggingface() {
        let hits = InferenceEngine::new()
            .search_huggingface(&AppSettings::default(), "smollm2", 5)
            .await
            .unwrap();
        assert!(hits.iter().all(|h| h.id.contains('/')) && !hits.is_empty());
    }

    #[tokio::test]
    #[ignore = "скачивает модель (~270 МБ) и запускает её"]
    async fn live_download_and_chat() {
        assert!(std::env::var_os("SILENIUM_DATA_DIR").is_some());
        let settings = AppSettings::default();
        let engine = InferenceEngine::new();
        if engine.resolve_model(InferenceEngine::STARTER_MODEL_ID).is_err() {
            engine
                .download_huggingface(&settings, InferenceEngine::STARTER_MODEL_REPO, &|_, _| {})
                .await
                .unwrap();
        }
        assert!(engine.verify_model(InferenceEngine::STARTER_MODEL_ID).unwrap());
        if !cfg!(feature = "embedded-llama") {
            crate::llama_runtime::ensure_llama_cli(false, &settings).await.unwrap();
        }

        let memory = MemoryStore::in_memory();
        let ask = |text: &str, chat: &str| ChatRequest {
            chat_id: chat.into(),
            model_id: "silenium-starter".into(),
            message: text.into(),
            attachments: vec![],
            system_prompt: Some("Answer in one short sentence.".into()),
            temperature: Some(0.0),
            max_tokens: Some(48),
            history: vec![],
        };
        let mut sink = Collect::default();
        let r = engine
            .chat(&settings, &memory, &ask("What is the capital of France?", "a"), None, Some(&mut sink), None)
            .unwrap();
        println!("{} / {} ms", r.content, r.latency_ms);
        assert!(r.content.contains("Paris"), "{}", r.content);
        assert_eq!(sink.0.trim(), r.content);

        // Длинный запрос: раньше всё, что больше 512 токенов, ломало движок.
        let long = "The quick brown fox jumps over the lazy dog. ".repeat(150);
        let r = engine
            .chat(&settings, &memory, &ask(&format!("{long}\nWhat animal jumps?"), "b"), None, None, None)
            .unwrap();
        println!("{} / {} токенов", r.content, r.prompt_tokens);
        assert!(!r.content.is_empty());

        let stop = AtomicBool::new(true);
        let r = engine
            .chat(&settings, &memory, &ask("Tell me a story", "c"), None, None, Some(&stop))
            .unwrap();
        assert!(r.cancelled);
    }

    #[derive(Default)]
    struct Collect(String);

    impl TokenSink for Collect {
        fn push(&mut self, delta: &str) {
            self.0.push_str(delta);
        }
        fn flush(&mut self) {}
        fn emitted_chars(&self) -> usize {
            self.0.len()
        }
    }
}
