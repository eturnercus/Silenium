use crate::llama_cli::{resolve_context_len, resolve_gpu_layers, LlamaCliConfig, LlamaCliRunner};
use crate::stream_sink::TokenSink;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone)]
pub struct GenerateResult {
    pub text: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// Пользователь остановил генерацию; `text` — то, что успело появиться.
    pub cancelled: bool,
}

#[derive(Debug, Clone)]
pub struct GenerateParams {
    pub model_path: String,
    pub messages: Vec<(String, String)>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
    /// Отрицательное значение — случайное зерно.
    pub seed: i64,
    pub n_ctx: u32,
    pub batch_size: u32,
    pub threads: u32,
    pub gpu_layers: u32,
    pub compute_device: String,
    pub gpu_memory_mb: u64,
    pub vram_reserve_mb: u64,
    pub ram_limit_mb: u64,
    pub mmap_enabled: bool,
    pub mlock_enabled: bool,
    pub kv_offload: bool,
    /// Грамматика ответа (GBNF), если нужна строгая форма.
    pub grammar: Option<String>,
    pub model_size_bytes: u64,
    pub prefer_cli: bool,
}

impl GenerateParams {
    fn context_len(&self) -> u32 {
        resolve_context_len(self.n_ctx, self.ram_limit_mb)
    }

    fn offloaded_layers(&self) -> u32 {
        resolve_gpu_layers(
            &self.compute_device,
            self.gpu_layers,
            self.gpu_memory_mb,
            self.vram_reserve_mb,
            self.model_size_bytes,
        )
    }
}

#[cfg(feature = "embedded-llama")]
mod embedded {
    use super::*;
    use llama_cpp_4::context::params::LlamaContextParams;
    use llama_cpp_4::llama_backend::LlamaBackend;
    use llama_cpp_4::llama_batch::LlamaBatch;
    use llama_cpp_4::model::params::LlamaModelParams;
    use llama_cpp_4::model::{AddBos, LlamaChatMessage, LlamaModel, Special};
    use llama_cpp_4::sampling::LlamaSampler;
    use parking_lot::Mutex;
    use std::num::NonZeroU32;
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    pub struct GgufRuntime {
        /// Последняя загруженная модель. Объявлена раньше `backend`, чтобы освободиться первой.
        model: Mutex<Option<(String, Arc<LlamaModel>)>>,
        backend: LlamaBackend,
    }

    impl GgufRuntime {
        pub fn new() -> Result<Self, String> {
            let mut backend = LlamaBackend::init().map_err(|e| format!("llama backend: {e}"))?;
            backend.void_logs();
            Ok(Self {
                backend,
                model: Mutex::new(None),
            })
        }

        fn load_model(
            &self,
            path: &str,
            gpu_layers: u32,
            mlock: bool,
        ) -> Result<Arc<LlamaModel>, String> {
            let key = format!("{path}|{gpu_layers}|{mlock}");
            let mut slot = self.model.lock();
            if let Some((k, m)) = slot.as_ref() {
                if *k == key {
                    return Ok(Arc::clone(m));
                }
            }
            // Прежняя модель выгружается до загрузки новой, чтобы не держать в памяти обе.
            *slot = None;
            let params = LlamaModelParams::default()
                .with_n_gpu_layers(gpu_layers)
                .with_use_mlock(mlock);
            let model = LlamaModel::load_from_file(&self.backend, Path::new(path), &params)
                .map_err(|e| format!("Не удалось загрузить GGUF: {e}"))?;
            let model = Arc::new(model);
            *slot = Some((key, Arc::clone(&model)));
            Ok(model)
        }

        pub fn generate(
            &self,
            p: GenerateParams,
            mut stream: Option<&mut dyn TokenSink>,
            cancel: Option<&AtomicBool>,
        ) -> Result<GenerateResult, String> {
            let is_cancelled = || cancel.is_some_and(|f| f.load(Ordering::SeqCst));
            let model = self.load_model(&p.model_path, p.offloaded_layers(), p.mlock_enabled)?;

            let messages = crate::chat_template::trim_messages_for_context(
                p.messages.clone(),
                p.context_len(),
                p.max_tokens.saturating_add(64),
            );
            let chat = messages
                .iter()
                .filter(|(_, c)| !c.trim().is_empty())
                .map(|(role, content)| {
                    LlamaChatMessage::new(role.clone(), content.clone())
                        .map_err(|e| format!("сообщение чата: {e}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if chat.is_empty() {
                return Err("Пустой запрос".into());
            }
            let prompt = match model.apply_chat_template(None, &chat, true) {
                Ok(s) => s,
                Err(_) => crate::chat_template::format_messages_prompt(&p.model_path, &messages)?,
            };

            let batch_size = p.batch_size.clamp(32, 4096) as usize;
            let threads = p.threads.max(1) as i32;
            let ctx_params = LlamaContextParams::default()
                .with_n_ctx(NonZeroU32::new(p.context_len()))
                .with_n_batch(batch_size as u32)
                .with_n_threads(threads)
                .with_n_threads_batch(threads)
                .with_offload_kqv(p.kv_offload);
            let mut ctx = model
                .new_context(&self.backend, ctx_params)
                .map_err(|e| format!("Контекст модели: {e}"))?;

            let tokens = model
                .str_to_token(&prompt, AddBos::Always)
                .map_err(|e| format!("Токенизация: {e}"))?;
            let prompt_tokens = tokens.len() as u32;
            let room = ctx.n_ctx().saturating_sub(prompt_tokens + 4);
            if tokens.is_empty() || room < 16 {
                return Err(
                    "Запрос не помещается в контекст. Увеличьте контекст в Настройки → Модель."
                        .into(),
                );
            }
            let max_tokens = p.max_tokens.max(16).min(room) as i32;

            // Запрос длиннее одного пакета подаётся частями; логиты нужны только последнему токену.
            let mut batch = LlamaBatch::new(batch_size, 1);
            let last = tokens.len() - 1;
            for (n, chunk) in tokens.chunks(batch_size).enumerate() {
                if is_cancelled() {
                    return Ok(GenerateResult {
                        text: String::new(),
                        prompt_tokens,
                        completion_tokens: 0,
                        cancelled: true,
                    });
                }
                batch.clear();
                for (i, token) in chunk.iter().enumerate() {
                    let pos = n * batch_size + i;
                    batch
                        .add(*token, pos as i32, &[0], pos == last)
                        .map_err(|e| format!("batch: {e}"))?;
                }
                ctx.decode(&mut batch)
                    .map_err(|e| format!("decode prompt: {e}"))?;
            }

            let temp = p.temperature.clamp(0.0, 2.0);
            let mut chain = vec![LlamaSampler::penalties_simple(
                64,
                p.repeat_penalty.clamp(1.0, 2.0),
            )];
            if p.top_k > 0 {
                chain.push(LlamaSampler::top_k(p.top_k.min(1000) as i32));
            }
            if p.top_p > 0.0 && p.top_p < 1.0 {
                chain.push(LlamaSampler::top_p(p.top_p.clamp(0.05, 1.0), 1));
            }
            if temp < 0.05 {
                chain.push(LlamaSampler::greedy());
            } else {
                let seed = u32::try_from(p.seed)
                    .unwrap_or_else(|_| uuid::Uuid::new_v4().as_u128() as u32);
                chain.push(LlamaSampler::temp(temp));
                chain.push(LlamaSampler::dist(seed));
            }
            let sampler = LlamaSampler::chain_simple(chain);

            let mut decoder = encoding_rs::UTF_8.new_decoder();
            let (mut output, mut shown) = (String::new(), String::new());
            let mut cancelled = false;
            let mut completion_tokens = 0u32;
            let mut n_cur = prompt_tokens as i32;
            let end = n_cur + max_tokens;
            while n_cur < end {
                if is_cancelled() {
                    cancelled = true;
                    break;
                }
                let token = sampler.sample(&ctx, batch.n_tokens() - 1);
                if model.is_eog_token(token) {
                    break;
                }
                let bytes = model
                    .token_to_bytes(token, Special::Tokenize)
                    .map_err(|e| format!("token decode: {e}"))?;
                output.reserve(bytes.len() * 3 + 16);
                let _ = decoder.decode_to_string(&bytes, &mut output, false);
                completion_tokens += 1;
                if crate::llm_sanitize::generation_should_stop(&output) {
                    break;
                }
                if let Some(s) = stream.as_mut() {
                    let (delta, now) = crate::llm_sanitize::stream_delta_since(&shown, &output);
                    shown = now;
                    s.push(&delta);
                }
                batch.clear();
                batch
                    .add(token, n_cur, &[0], true)
                    .map_err(|e| format!("batch step: {e}"))?;
                n_cur += 1;
                ctx.decode(&mut batch)
                    .map_err(|e| format!("decode step: {e}"))?;
            }

            let text = crate::llm_sanitize::sanitize_llm_output(&output);
            if text.is_empty() && !cancelled {
                return Err("модель не вернула текст".into());
            }
            Ok(GenerateResult {
                text,
                prompt_tokens,
                completion_tokens,
                cancelled,
            })
        }
    }
}

/// Без `embedded-llama` встроенного движка нет, и вся работа идёт через llama-cli.
#[cfg(not(feature = "embedded-llama"))]
mod embedded {
    use super::*;

    pub struct GgufRuntime;

    impl GgufRuntime {
        pub fn new() -> Result<Self, String> {
            Err("встроенного движка нет в этой сборке".into())
        }

        pub fn generate(
            &self,
            _p: GenerateParams,
            _stream: Option<&mut dyn TokenSink>,
            _cancel: Option<&AtomicBool>,
        ) -> Result<GenerateResult, String> {
            Err("встроенного движка нет в этой сборке".into())
        }
    }
}

pub use embedded::GgufRuntime;

/// Запускает предпочтительный движок, при ошибке — второй. Если не сработал ни один,
/// возвращает причины обоих.
pub fn generate_with_best_backend(
    embedded: Option<&GgufRuntime>,
    p: GenerateParams,
    mut stream: Option<&mut dyn TokenSink>,
    cancel: Option<&AtomicBool>,
) -> Result<GenerateResult, String> {
    if p.model_path.to_lowercase().contains("mmproj") {
        return Err("Файл mmproj — проектор для изображений, не языковая модель. \
             Скачайте основной .gguf без mmproj в имени."
            .into());
    }
    let cli_first = p.prefer_cli || embedded.is_none();
    let mut errors = Vec::new();
    for use_cli in [cli_first, !cli_first] {
        // Короткое заимствование: приёмник нужен и второй попытке.
        let sink: Option<&mut dyn TokenSink> = match stream.as_mut() {
            Some(s) => Some(&mut **s),
            None => None,
        };
        let result = match (use_cli, embedded) {
            (true, _) => run_cli_backend(&p, sink, cancel).map_err(|e| format!("llama-cli: {e}")),
            (false, Some(rt)) => rt
                .generate(p.clone(), sink, cancel)
                .map_err(|e| format!("Silenium Core: {e}")),
            (false, None) => continue,
        };
        match result {
            Ok(r) => return Ok(r),
            Err(e) => {
                tracing::warn!("{e}");
                errors.push(e);
            }
        }
        // Часть ответа уже на экране: второй движок дописал бы к ней другой ответ.
        if stream.as_ref().is_some_and(|s| s.emitted_chars() > 0) {
            break;
        }
    }
    Err(errors.join("; "))
}

fn run_cli_backend(
    p: &GenerateParams,
    mut stream: Option<&mut dyn TokenSink>,
    cancel: Option<&AtomicBool>,
) -> Result<GenerateResult, String> {
    let n_ctx = p.context_len();
    let messages = crate::chat_template::trim_messages_for_context(
        p.messages.clone(),
        n_ctx,
        p.max_tokens.saturating_add(64),
    );
    let cfg = LlamaCliConfig {
        prompt: crate::chat_template::format_messages_prompt(&p.model_path, &messages)?,
        model_path: p.model_path.clone(),
        temperature: p.temperature,
        max_tokens: p.max_tokens,
        top_p: p.top_p,
        top_k: p.top_k,
        repeat_penalty: p.repeat_penalty,
        seed: p.seed,
        n_ctx,
        batch_size: p.batch_size.clamp(32, 4096),
        threads: p.threads,
        gpu_layers: p.offloaded_layers(),
        mlock: p.mlock_enabled,
        mmap: p.mmap_enabled,
        kv_offload: p.kv_offload,
        grammar: p.grammar.clone(),
    };
    if let Some(bin) = crate::llama_runtime::resolve_server_binary() {
        let mut cb = |delta: &str| {
            if let Some(s) = stream.as_mut() {
                s.push(delta);
            }
        };
        match crate::llama_server::generate(&bin, &cfg, Some(&mut cb), cancel) {
            Ok(r) => {
                return Ok(GenerateResult {
                    text: r.text,
                    prompt_tokens: r.prompt_tokens,
                    completion_tokens: r.completion_tokens,
                    cancelled: r.cancelled,
                })
            }
            // Часть ответа уже на экране: второй способ дописал бы к ней другой ответ.
            Err(e) if stream.as_ref().is_some_and(|s| s.emitted_chars() > 0) => return Err(format!("llama-server: {e}")),
            Err(e) => tracing::warn!("llama-server: {e}; пробую разовый запуск"),
        }
    }
    let (text, cancelled) = match stream {
        Some(s) => {
            let mut cb = |delta: &str| s.push(delta);
            LlamaCliRunner::generate(&cfg, Some(&mut cb), cancel)?
        }
        None => LlamaCliRunner::generate(&cfg, None, cancel)?,
    };
    Ok(GenerateResult {
        prompt_tokens: crate::memory::estimate_tokens(&cfg.prompt),
        completion_tokens: crate::memory::estimate_tokens(&text),
        text,
        cancelled,
    })
}

pub fn is_legacy_stub(text: &str) -> bool {
    text.starts_with("Silenium | Модель:") || text.starts_with("Silenium | Model:")
}
