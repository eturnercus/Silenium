use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

static CLOSING: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Счётчик работающих процессов модели.
struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Общее для всех программ llama.cpp: без окна консоли и без пустого ожидания потоков.
/// Ожидающие потоки крутились вхолостую, и рядом с тяжёлой программой модель почти
/// останавливалась: ответ за 9 секунд растягивался больше чем на 22.
pub fn tune(cmd: &mut Command) {
    cmd.env("OMP_WAIT_POLICY", "PASSIVE").env("KMP_BLOCKTIME", "0");
    #[cfg(target_os = "android")]
    if let Some(dir) = crate::app_paths::android_native_dir() {
        cmd.env("LD_LIBRARY_PATH", dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

pub fn is_closing() -> bool {
    CLOSING.load(Ordering::SeqCst)
}

/// Перед выходом из программы: процесс модели и файл с запросом не должны остаться после неё.
pub fn shutdown() {
    CLOSING.store(true, Ordering::SeqCst);
    crate::llama_server::stop();
    let start = Instant::now();
    while RUNNING.load(Ordering::SeqCst) > 0 && start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(20));
    }
}

pub struct LlamaCliConfig {
    pub model_path: String,
    pub prompt: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
    pub seed: i64,
    pub n_ctx: u32,
    pub batch_size: u32,
    pub threads: u32,
    pub gpu_layers: u32,
    pub mlock: bool,
    pub mmap: bool,
    pub kv_offload: bool,
    /// Грамматика ответа (GBNF), если нужна строгая форма.
    pub grammar: Option<String>,
}

pub struct LlamaCliRunner;

impl LlamaCliRunner {
    fn build_command(bin: &Path, cfg: &LlamaCliConfig, prompt_file: &Path) -> Command {
        let mut cmd = Command::new(bin);
        // Запрос идёт файлом: длина командной строки Windows ограничена 32 КБ.
        cmd.arg("-m").arg(&cfg.model_path).arg("-f").arg(prompt_file);
        for (flag, value) in [
            ("-n", cfg.max_tokens.to_string()),
            ("-c", cfg.n_ctx.to_string()),
            ("-b", cfg.batch_size.to_string()),
            ("-t", cfg.threads.max(1).to_string()),
            ("--temp", format!("{:.2}", cfg.temperature.clamp(0.0, 2.0))),
            ("--top-p", format!("{:.2}", cfg.top_p.clamp(0.0, 1.0))),
            ("--top-k", cfg.top_k.to_string()),
            ("--repeat-penalty", format!("{:.2}", cfg.repeat_penalty.clamp(1.0, 2.0))),
            ("--seed", cfg.seed.max(-1).to_string()),
            ("-ngl", cfg.gpu_layers.to_string()),
        ] {
            cmd.arg(flag).arg(value);
        }
        cmd.args(["--no-display-prompt", "--simple-io", "--no-escape", "-no-cnv"]);
        if let Some(g) = &cfg.grammar {
            cmd.arg("--grammar").arg(g);
        }
        if cfg.mlock {
            cmd.arg("--mlock");
        }
        if !cfg.mmap {
            cmd.arg("--no-mmap");
        }
        if !cfg.kv_offload {
            cmd.arg("--no-kv-offload");
        }
        cmd
    }

    /// Возвращает текст и признак остановки пользователем.
    pub fn generate(
        cfg: &LlamaCliConfig,
        mut on_delta: Option<&mut dyn FnMut(&str)>,
        cancel: Option<&AtomicBool>,
    ) -> Result<(String, bool), String> {
        let bin = crate::llama_runtime::resolve_cli_binary()
            .ok_or("программа не установлена (Настройки → Модель → «Установить llama-cli»)")?;
        if !Path::new(&cfg.model_path).exists() {
            return Err(format!("файл модели не найден: {}", cfg.model_path));
        }
        let _running = Running::new();
        let prompt_file = TempFile::create(&cfg.prompt)?;
        let mut cmd = Self::build_command(&bin, cfg, &prompt_file.0);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        tune(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("не удалось запустить {}: {e}", bin.display()))?;
        let mut stdout = child.stdout.take().ok_or("нет stdout")?;
        let mut stderr = child.stderr.take().ok_or("нет stderr")?;

        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let errors = thread::spawn(move || {
            let mut all = Vec::new();
            let _ = stderr.read_to_end(&mut all);
            String::from_utf8_lossy(&all).into_owned()
        });

        let mut bytes: Vec<u8> = Vec::new();
        let mut shown = String::new();
        let (mut cancelled, mut stopped_early) = (false, false);
        loop {
            // Остановка срабатывает и тогда, когда модель ещё ничего не выдала.
            if CLOSING.load(Ordering::SeqCst) || cancel.is_some_and(|f| f.load(Ordering::SeqCst)) {
                cancelled = true;
                break;
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => {
                    bytes.extend(chunk);
                    let full = valid_utf8_prefix(&bytes);
                    if crate::llm_sanitize::generation_should_stop(full) {
                        stopped_early = true;
                        break;
                    }
                    let (delta, now) =
                        crate::llm_sanitize::stream_delta_since(&shown, strip_end_mark(full));
                    shown = now;
                    if let Some(cb) = on_delta.as_mut().filter(|_| !delta.is_empty()) {
                        cb(&delta);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if cancelled || stopped_early {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|e| format!("ожидание процесса: {e}"))?;
        let errors = errors.join().unwrap_or_default();
        if !status.success() && !cancelled && !stopped_early {
            return Err(format!("код {:?}: {}", status.code(), error_tail(&errors)));
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = crate::llm_sanitize::sanitize_llm_output(strip_end_mark(&text));
        if text.is_empty() && !cancelled {
            return Err("модель не вернула текст".into());
        }
        Ok((text, cancelled))
    }
}

struct TempFile(PathBuf);

impl TempFile {
    fn create(prompt: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("silenium-{}.txt", uuid::Uuid::new_v4()));
        // llama.cpp отрезает от файла один завершающий перевод строки.
        std::fs::write(&path, format!("{prompt}\n"))
            .map_err(|e| format!("временный файл: {e}"))?;
        Ok(Self(path))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn strip_end_mark(text: &str) -> &str {
    text.trim_end().trim_end_matches("[end of text]")
}

/// Часть буфера без разрезанного посередине символа.
fn valid_utf8_prefix(bytes: &[u8]) -> &str {
    match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default(),
    }
}

pub fn error_tail(stderr: &str) -> String {
    let mut lines: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("error") || l.contains("failed"))
        .collect();
    if lines.is_empty() {
        lines = stderr.lines().collect();
    }
    lines[lines.len().saturating_sub(3)..].join(" | ")
}

pub fn resolve_gpu_layers(
    compute_device: &str,
    configured: u32,
    gpu_memory_mb: u64,
    vram_reserve_mb: u64,
    model_size_bytes: u64,
) -> u32 {
    if compute_device == "cpu" {
        return 0;
    }
    if configured > 0 {
        return configured;
    }
    if compute_device == "auto" && gpu_memory_mb == 0 {
        return 0;
    }
    let avail = gpu_memory_mb.saturating_sub(vram_reserve_mb);
    let mut layers = if avail >= 12_000 {
        99
    } else if avail >= 8_000 {
        40
    } else if avail >= 6_000 {
        28
    } else if avail >= 4_000 {
        20
    } else if avail >= 2_000 {
        10
    } else {
        0
    };

    if model_size_bytes > 0 && avail > 0 {
        let model_mb = model_size_bytes / (1024 * 1024);
        let vram_mb = avail;
        if model_mb > vram_mb {
            let ratio = (vram_mb as f64 / model_mb as f64).clamp(0.12, 0.92);
            layers = ((layers as f64) * ratio).round() as u32;
            layers = layers.max(4).min(99);
        }
    }
    layers
}

pub fn resolve_context_len(requested: u32, ram_limit_mb: u64) -> u32 {
    let base = requested.clamp(2048, 131_072);
    if ram_limit_mb < 12_000 {
        base.min(8192)
    } else if ram_limit_mb < 16_000 {
        base.min(16_384)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_cyrillic_character_waits_for_the_rest() {
        let b = "Да".as_bytes();
        assert_eq!(valid_utf8_prefix(&b[..3]), "Д");
        assert_eq!(valid_utf8_prefix(b), "Да");
    }

    #[test]
    fn prompt_file_is_removed() {
        let f = TempFile::create("x").unwrap();
        let path = f.0.clone();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x\n");
        drop(f);
        assert!(!path.exists());
    }
}
