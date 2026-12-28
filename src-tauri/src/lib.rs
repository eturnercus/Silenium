mod agent_tools;
mod agent_webview;
mod agent_workspace;
mod agents;
mod app_paths;
mod attachments;
mod chat_template;
mod desktop_agent;
mod devices;
mod gguf_runner;
mod inference;
mod inference_cancel;
mod llama_cli;
mod llama_runtime;
mod llama_server;
mod llm_sanitize;
mod memory;
mod moe;
mod network;
mod settings;
mod settings_engine;
mod skills;
mod storage_crypto;
mod stream_sink;

use agent_webview::AgentWebView;
use agents::{AgentOrchestrator, LiveHost, TeamRequest};
use desktop_agent::{BrowserAction, Caller, DesktopAgent};
use inference::{ChatRequest, HistoryMessage, InferenceEngine};
use inference_cancel::CancelRegistry;
use memory::MemoryStore;
use network::{FetchPolicy, NetworkManager};
use parking_lot::Mutex;
use settings::{load_settings, save_settings, AppSettings, ChatOverride};
use std::sync::Arc;
use stream_sink::{StreamSink, TokenSink, STREAM_BUFFER_MS};
use tauri::{AppHandle, Emitter, State};

pub struct AppState {
    pub settings: Mutex<AppSettings>,
    pub memory: Arc<MemoryStore>,
    pub network: Arc<NetworkManager>,
    pub inference: Arc<InferenceEngine>,
    pub agents: Arc<AgentOrchestrator>,
    pub cancel: Arc<CancelRegistry>,
    pub desktop: Arc<DesktopAgent>,
    pub webview: Arc<AgentWebView>,
}

/// Тяжёлая работа уходит из главного потока, чтобы окно не замирало.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("внутренняя ошибка: {e}"))
}

// ─── Настройки ──────────────────────────────────────────────────────────────

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.lock().clone()
}

fn apply_settings(state: &AppState, mut next: AppSettings) -> Result<(), String> {
    let mut current = state.settings.lock();
    // Права чатов меняет только sync_chat_overrides: у окна может быть старая копия.
    next.per_chat_overrides = current.per_chat_overrides.clone();
    state
        .memory
        .configure(next.security.encrypt_memory_at_rest, next.memory.ltm_max_entries)?;
    save_settings(&next)?;
    settings_engine::audit_log(&next, "settings", "настройки изменены");
    *current = next;
    Ok(())
}

#[tauri::command]
fn update_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    apply_settings(&state, settings)
}

/// Возвращает настройки к исходным. Команды агентов — работа пользователя, они остаются.
#[tauri::command]
fn reset_settings_cmd(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let next = {
        let s = state.settings.lock();
        AppSettings {
            language: s.language.clone(),
            first_run_completed: s.first_run_completed,
            onboarding_step: s.onboarding_step,
            agent_groups: s.agent_groups.clone(),
            ..Default::default()
        }
    };
    apply_settings(&state, next)?;
    Ok(state.settings.lock().clone())
}

#[tauri::command]
fn sync_chat_overrides(
    state: State<'_, AppState>,
    chat_id: String,
    overrides: ChatOverride,
) -> Result<(), String> {
    let mut settings = state.settings.lock();
    settings.per_chat_overrides.insert(chat_id, overrides);
    save_settings(&settings)
}

/// Удаляет данные чата: его права, короткую и долгую память.
#[tauri::command]
fn forget_chat(state: State<'_, AppState>, chat_id: String) -> Result<(), String> {
    state.cancel.cancel(&chat_id);
    state.memory.forget_chat(&chat_id)?;
    let mut settings = state.settings.lock();
    settings.per_chat_overrides.remove(&chat_id);
    save_settings(&settings)
}

// ─── Чат ────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn send_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<inference::ChatResponse, String> {
    let settings = state.settings.lock().clone();
    let chat_id = request.chat_id.clone();
    let flag = state.cancel.begin(&chat_id);

    let mut web = None;
    let allow = settings_engine::internet_allowed(&settings, Some(&chat_id));
    if network::message_wants_web_search(&request.message) || (allow && network::message_needs_fresh_facts(&request.message)) {
        let policy = FetchPolicy::from_settings(&settings, allow);
        let mut found = state
            .network
            .lookup(&request.message, &policy, Some(chat_id.clone()), None)
            .await;
        found.summary = settings_engine::neutralize_untrusted(&settings, &found.summary);
        web = Some(found);
    }

    let inference = Arc::clone(&state.inference);
    let memory = Arc::clone(&state.memory);
    let cancel = Arc::clone(&state.cancel);
    let network = Arc::clone(&state.network);
    blocking(move || {
        // Модель ищет сама только в чате, которому разрешён интернет.
        let online = settings_engine::internet_allowed(&settings, Some(&chat_id));
        let policy = FetchPolicy::from_settings(&settings, online);
        let find = |query: &str| {
            tauri::async_runtime::block_on(network.search(query, &policy, Some(chat_id.clone()), None)).map(|(text, _)| text)
        };
        let mut sink = settings
            .inference
            .streaming
            .then(|| StreamSink::for_chat(app, chat_id.clone(), STREAM_BUFFER_MS));
        let result = inference.chat(
            &settings,
            &memory,
            &request,
            web.as_ref(),
            online.then_some(&find as inference::SearchFn),
            sink.as_mut().map(|s| s as &mut dyn TokenSink),
            Some(&flag),
        );
        // Последние слова уходят в окно раньше, чем полный ответ.
        if let Some(s) = &mut sink {
            s.flush();
        }
        cancel.finish(&chat_id, &flag);
        result
    })
    .await?
}

#[tauri::command]
fn stop_chat(state: State<'_, AppState>, chat_id: String) {
    state.cancel.cancel(&chat_id);
}

// ─── Агенты ─────────────────────────────────────────────────────────────────

#[tauri::command]
async fn run_agent_team(
    app: AppHandle,
    state: State<'_, AppState>,
    group_id: String,
    prompt: String,
    chat_id: Option<String>,
    model_id: Option<String>,
    history: Option<Vec<HistoryMessage>>,
) -> Result<agents::AgentTask, String> {
    let settings = state.settings.lock().clone();
    let host = LiveHost {
        app,
        settings: settings.clone(),
        inference: Arc::clone(&state.inference),
        network: Arc::clone(&state.network),
        desktop: Arc::clone(&state.desktop),
        webview: Arc::clone(&state.webview),
        chat_id: chat_id.clone(),
        default_model: model_id.unwrap_or_default(),
    };
    let request = TeamRequest {
        group_id,
        prompt,
        chat_id,
        history: history.unwrap_or_default(),
    };
    state
        .agents
        .run(&host, &settings, &state.memory, &state.cancel, request)
        .await
}

#[tauri::command]
fn stop_agent_team(state: State<'_, AppState>, task_id: Option<String>) {
    state.agents.stop(&state.cancel, task_id.as_deref());
}

#[tauri::command]
fn stop_agent_member(state: State<'_, AppState>, task_id: String, agent_id: String) {
    state.cancel.cancel(&format!("{task_id}:{agent_id}"));
}

// ─── Скилы ──────────────────────────────────────────────────────────────────

#[tauri::command]
async fn list_skills() -> Result<Vec<skills::Skill>, String> {
    blocking(|| skills::list(&skills::root())).await
}

#[tauri::command]
async fn save_skill(
    id: Option<String>,
    name: String,
    description: String,
    instructions: String,
) -> Result<skills::Skill, String> {
    blocking(move || skills::save(&skills::root(), id.as_deref(), &name, &description, &instructions)).await?
}

#[tauri::command]
async fn import_skill(path: String) -> Result<skills::Skill, String> {
    blocking(move || skills::import(&skills::root(), path.as_ref())).await?
}

#[tauri::command]
async fn delete_skill(id: String) -> Result<(), String> {
    blocking(move || skills::delete(&skills::root(), &id)).await?
}

// ─── Браузер агента ─────────────────────────────────────────────────────────

#[tauri::command]
fn get_desktop_agent_state(state: State<'_, AppState>) -> desktop_agent::DesktopAgentSnapshot {
    state.desktop.snapshot(&state.webview)
}

async fn browse(app: AppHandle, state: State<'_, AppState>, action: BrowserAction) -> Result<(), String> {
    let settings = state.settings.lock().clone();
    state
        .desktop
        .act(&app, &state.network, &settings, &state.webview, action, Caller::default())
        .await
        .map(|_| ())
}

#[tauri::command]
async fn browser_navigate_in_app(app: AppHandle, state: State<'_, AppState>, url: String) -> Result<(), String> {
    browse(app, state, BrowserAction::Open(url)).await
}

#[tauri::command]
async fn browser_search_in_app(app: AppHandle, state: State<'_, AppState>, query: String) -> Result<(), String> {
    browse(app, state, BrowserAction::Search(query)).await
}

#[tauri::command]
async fn browser_click_in_app(app: AppHandle, state: State<'_, AppState>, link_index: usize) -> Result<(), String> {
    browse(app, state, BrowserAction::Click(link_index)).await
}

// Команды с окнами асинхронные: в Windows создание окна из главного потока зависает.
#[tauri::command]
async fn set_agent_webview_live(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let settings = state.settings.lock().clone();
    desktop_agent::ensure_enabled(&settings)?;
    state.webview.set_live(&app, &settings, enabled)?;
    let snapshot = state.desktop.snapshot(&state.webview);
    if enabled && !snapshot.browser.url.is_empty() {
        state.webview.open(&app, &settings, &snapshot.browser.url)?;
    }
    app.emit(desktop_agent::DESKTOP_AGENT_EVENT, snapshot)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn show_agent_webview(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.webview.show(&app)
}

// ─── Сеть и журналы ─────────────────────────────────────────────────────────

#[tauri::command]
async fn web_search(state: State<'_, AppState>, query: String) -> Result<String, String> {
    let settings = state.settings.lock().clone();
    let policy = FetchPolicy::from_settings(&settings, settings.network.allow_internet);
    state.network.search(&query, &policy, None, None).await.map(|(text, _)| text)
}

#[tauri::command]
fn get_network_logs(state: State<'_, AppState>) -> Vec<network::NetworkRequestLog> {
    state.network.get_logs()
}

#[tauri::command]
fn get_audit_logs(max_lines: Option<usize>) -> Vec<String> {
    settings_engine::read_audit_log_tail(max_lines.unwrap_or(200))
}

// ─── Память ─────────────────────────────────────────────────────────────────

#[tauri::command]
fn get_memory_stm(state: State<'_, AppState>, chat_id: String) -> Vec<memory::StmEntry> {
    state.memory.get_stm(&chat_id)
}

#[tauri::command]
fn get_memory_ltm(state: State<'_, AppState>, chat_id: Option<String>) -> Vec<memory::MemoryEntry> {
    state.memory.get_all_ltm(chat_id.as_deref())
}

#[tauri::command]
fn transfer_memory(
    state: State<'_, AppState>,
    entry_ids: Vec<String>,
    to_chat: String,
) -> Result<memory::MemoryTransferResult, String> {
    let settings = state.settings.lock().clone();
    if !settings.memory.cross_chat_transfer {
        return Err("Перенос между чатами выключен в настройках памяти".into());
    }
    settings_engine::audit_log(&settings, "memory", &format!("перенос записей: {}", entry_ids.len()));
    state.memory.transfer_memory(&entry_ids, &to_chat, None)
}

#[tauri::command]
fn consolidate_memory(state: State<'_, AppState>, chat_id: String, model_id: String) -> Option<memory::MemoryEntry> {
    state.memory.consolidate_stm_to_ltm(&chat_id, &model_id)
}

// ─── Модели ─────────────────────────────────────────────────────────────────

#[tauri::command]
fn list_models(state: State<'_, AppState>) -> Vec<inference::ModelInfo> {
    state.inference.list_models()
}

#[tauri::command]
fn scan_local_models(state: State<'_, AppState>) -> Vec<inference::ModelInfo> {
    state.inference.scan_directory()
}

#[tauri::command]
fn load_model(state: State<'_, AppState>, path: String) -> Result<inference::ModelInfo, String> {
    state.inference.load_model(&path)
}

#[tauri::command]
async fn verify_model(state: State<'_, AppState>, model_id: String) -> Result<bool, String> {
    let inference = Arc::clone(&state.inference);
    blocking(move || inference.verify_model(&model_id)).await?
}

#[tauri::command]
fn get_models_directory() -> String {
    inference::models_directory().to_string_lossy().into()
}

#[tauri::command]
async fn search_huggingface_models(
    state: State<'_, AppState>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<inference::HfModelHit>, String> {
    let settings = state.settings.lock().clone();
    state
        .inference
        .search_huggingface(&settings, &query, limit.unwrap_or(20))
        .await
}

#[tauri::command]
async fn download_huggingface_model(
    app: AppHandle,
    state: State<'_, AppState>,
    repo: String,
) -> Result<inference::DownloadResult, String> {
    let settings = state.settings.lock().clone();
    let id = repo.clone();
    let progress = move |received: u64, total: u64| {
        let _ = app.emit(
            "model-download",
            serde_json::json!({ "repo": id, "received": received, "total": total }),
        );
    };
    state.inference.download_huggingface(&settings, &repo, &progress).await
}

#[tauri::command]
async fn download_starter_model(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<inference::DownloadResult, String> {
    download_huggingface_model(app, state, InferenceEngine::STARTER_MODEL_REPO.into()).await
}

#[tauri::command]
fn get_llama_runtime_status(state: State<'_, AppState>) -> llama_runtime::LlamaRuntimeStatus {
    llama_runtime::runtime_status_for(&state.settings.lock())
}

#[tauri::command]
async fn ensure_llama_runtime(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<llama_runtime::LlamaRuntimeStatus, String> {
    let settings = state.settings.lock().clone();
    llama_runtime::ensure_llama_cli(force.unwrap_or(false), &settings).await?;
    Ok(llama_runtime::runtime_status_for(&settings))
}

// ─── Устройства ─────────────────────────────────────────────────────────────

#[tauri::command]
fn get_device_status(state: State<'_, AppState>) -> devices::DeviceStatus {
    devices::get_status(&state.settings.lock().devices)
}

#[tauri::command]
async fn capture_screen(state: State<'_, AppState>, ocr: bool) -> Result<devices::CaptureResult, String> {
    let s = state.settings.lock().devices.clone();
    blocking(move || devices::capture_screen(&s, ocr)).await
}

#[tauri::command]
async fn capture_audio(state: State<'_, AppState>, transcribe: bool) -> Result<devices::CaptureResult, String> {
    let s = state.settings.lock().devices.clone();
    blocking(move || devices::capture_audio(&s, transcribe)).await
}

#[tauri::command]
async fn capture_camera(state: State<'_, AppState>) -> Result<devices::CaptureResult, String> {
    let s = state.settings.lock().devices.clone();
    blocking(move || devices::capture_camera(&s)).await
}

#[tauri::command]
fn get_system_info(state: State<'_, AppState>) -> serde_json::Value {
    serde_json::json!({
        "ramLimitMb": state.settings.lock().system.ram_limit_mb,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn init_logging(level: &str) {
    let level = level.parse().unwrap_or(tracing::Level::INFO);
    let _ = tracing_subscriber::fmt().with_max_level(level).try_init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Общей временной папки у приложений Android нет.
    #[cfg(target_os = "android")]
    {
        let tmp = app_paths::app_data_dir().join("tmp");
        let _ = std::fs::create_dir_all(&tmp);
        std::env::set_var("TMPDIR", tmp);
    }
    let settings = load_settings();
    init_logging(&settings.advanced.log_level);
    settings_engine::prune_audit_log(settings.security.audit_log_retention_days);
    let memory = MemoryStore::new();
    if let Err(e) = memory.configure(
        settings.security.encrypt_memory_at_rest,
        settings.memory.ltm_max_entries,
    ) {
        tracing::error!("память: {e}");
    }
    let state = AppState {
        settings: Mutex::new(settings),
        memory: Arc::new(memory),
        network: Arc::new(NetworkManager::new()),
        inference: Arc::new(InferenceEngine::new()),
        agents: Arc::default(),
        cancel: Arc::default(),
        desktop: Arc::default(),
        webview: Arc::default(),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_settings,
            update_settings,
            reset_settings_cmd,
            sync_chat_overrides,
            forget_chat,
            send_chat,
            stop_chat,
            run_agent_team,
            stop_agent_team,
            stop_agent_member,
            list_skills,
            save_skill,
            import_skill,
            delete_skill,
            get_desktop_agent_state,
            browser_navigate_in_app,
            browser_search_in_app,
            browser_click_in_app,
            set_agent_webview_live,
            show_agent_webview,
            web_search,
            get_network_logs,
            get_audit_logs,
            get_memory_stm,
            get_memory_ltm,
            transfer_memory,
            consolidate_memory,
            list_models,
            scan_local_models,
            load_model,
            verify_model,
            get_models_directory,
            search_huggingface_models,
            download_huggingface_model,
            download_starter_model,
            get_llama_runtime_status,
            ensure_llama_runtime,
            get_device_status,
            capture_screen,
            capture_audio,
            capture_camera,
            get_system_info,
        ])
        .build(tauri::generate_context!())
        .expect("не удалось запустить Silenium")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                llama_cli::shutdown();
            }
        });
}
