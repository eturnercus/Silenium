//! llama-server из набора llama.cpp: модель остаётся в памяти между сообщениями.
//!
//! Он же правильно считает гибридные модели (Granite H): llama-completion на них ошибается.
//! Сервер слушает только этот компьютер, порт случайный, ключ новый при каждом запуске.

use parking_lot::Mutex;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::llama_cli::{is_closing, LlamaCliConfig};

/// Модель без дела занимает память недолго.
const IDLE: Duration = Duration::from_secs(300);
const START_LIMIT: Duration = Duration::from_secs(600);

struct Server {
    child: Child,
    port: u16,
    key: String,
    /// Модель и параметры запуска: при другом наборе сервер перезапускается.
    launch: Vec<String>,
    log: Arc<Mutex<String>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
static LAST_USE: Mutex<Option<Instant>> = Mutex::new(None);
/// Одна генерация за раз: сервер не остановят и не заменят посреди ответа.
static BUSY: Mutex<()> = Mutex::new(());

pub struct Reply {
    pub text: String,
    pub cancelled: bool,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

/// Выгружает модель. Нужно перед выходом, заменой файла модели и обновлением llama.cpp.
pub fn stop() {
    SERVER.lock().take();
}

fn launch_args(cfg: &LlamaCliConfig) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    for (flag, value) in [
        ("-m", cfg.model_path.clone()),
        ("-c", cfg.n_ctx.to_string()),
        ("-b", cfg.batch_size.to_string()),
        ("-t", cfg.threads.max(1).to_string()),
        ("-ngl", cfg.gpu_layers.to_string()),
        ("-np", "1".into()),
        // Сколько памяти можно отдать под прежние запросы: агенты чередуют свои инструкции.
        ("--cache-ram", if cfg!(target_os = "android") { "64" } else { "512" }.into()),
    ] {
        args.extend([flag.to_string(), value]);
    }
    args.extend(["--no-webui", "--no-slots"].map(String::from));
    for (on, flag) in [(cfg.mlock, "--mlock"), (!cfg.mmap, "--no-mmap"), (!cfg.kv_offload, "--no-kv-offload")] {
        if on {
            args.push(flag.into());
        }
    }
    args
}

fn start(bin: &Path, cfg: &LlamaCliConfig) -> Result<Server, String> {
    // Порт выбирает система; занять его за эти миллисекунды почти некому, а чужой сервер не примет ключ.
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let key = uuid::Uuid::new_v4().simple().to_string();
    let launch = launch_args(cfg);
    let mut cmd = Command::new(bin);
    cmd.args(&launch)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .env("LLAMA_API_KEY", &key)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::llama_cli::tune(&mut cmd);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn prctl(option: i32, arg: u64, ...) -> i32;
        }
        // PR_SET_PDEATHSIG, SIGKILL: сервер не переживёт программу.
        cmd.pre_exec(|| {
            prctl(1, 9);
            Ok(())
        });
    }
    let log = Arc::new(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel();
    let sink = Arc::clone(&log);
    // Сервер запускает поток, который живёт столько же, сколько он: Linux следит именно за потоком.
    thread::spawn(move || {
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return drop(tx.send(Err(e.to_string()))),
        };
        let stderr = child.stderr.take();
        #[cfg(windows)]
        tie_to_program(&child);
        let _ = tx.send(Ok(child));
        let mut buf = [0u8; 4096];
        let mut stderr = stderr;
        while let Some(n) = stderr.as_mut().and_then(|s| s.read(&mut buf).ok()).filter(|n| *n > 0) {
            let mut log = sink.lock();
            log.push_str(&String::from_utf8_lossy(&buf[..n]));
            if log.len() > 16_000 {
                let from = (log.len() - 8_000..).find(|i| log.is_char_boundary(*i)).unwrap_or(0);
                log.drain(..from);
            }
        }
    });
    let child = rx.recv().map_err(|e| e.to_string())?.map_err(|e| format!("не удалось запустить: {e}"))?;
    Ok(Server { child, port, key, launch, log })
}

/// Windows закрывает сервер вместе с программой, даже если она упала.
#[cfg(windows)]
fn tie_to_program(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    unsafe {
        let job = *JOB.get_or_init(|| {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            );
            job as usize
        });
        AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
    }
}

fn request(port: u16, key: &str, head: &str, body: &str) -> std::io::Result<TcpStream> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_nodelay(true)?;
    write!(
        s,
        "{head} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(s)
}

fn healthy(port: u16, key: &str) -> bool {
    let mut first = [0u8; 12];
    request(port, key, "GET /health", "")
        .and_then(|mut s| {
            s.set_read_timeout(Some(Duration::from_secs(2)))?;
            s.read_exact(&mut first)
        })
        .is_ok()
        && &first[9..] == b"200"
}

fn stopped(cancel: Option<&AtomicBool>) -> bool {
    is_closing() || cancel.is_some_and(|f| f.load(Ordering::SeqCst))
}

/// Порт и ключ готового сервера. `None` — пользователь нажал «Стоп» во время загрузки.
fn ready(bin: &Path, cfg: &LlamaCliConfig, cancel: Option<&AtomicBool>) -> Result<Option<(u16, String)>, String> {
    {
        let mut slot = SERVER.lock();
        let fits = slot.as_mut().is_some_and(|s| s.launch == launch_args(cfg) && matches!(s.child.try_wait(), Ok(None)));
        if !fits {
            // Сначала освобождается память прежней модели.
            slot.take();
            *slot = Some(start(bin, cfg)?);
            unload_when_idle();
        }
    }
    let begun = Instant::now();
    loop {
        if stopped(cancel) {
            return Ok(None);
        }
        let (port, key) = {
            let mut slot = SERVER.lock();
            let s = slot.as_mut().ok_or("сервер остановлен")?;
            if let Ok(Some(code)) = s.child.try_wait() {
                let why = crate::llama_cli::error_tail(&s.log.lock());
                slot.take();
                return Err(format!("завершился при загрузке ({code}): {why}"));
            }
            (s.port, s.key.clone())
        };
        if healthy(port, &key) {
            return Ok(Some((port, key)));
        }
        if begun.elapsed() > START_LIMIT {
            stop();
            return Err("модель не загрузилась за 10 минут".into());
        }
        thread::sleep(Duration::from_millis(60));
    }
}

fn unload_when_idle() {
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(15));
            if let Some(_free) = BUSY.try_lock() {
                if LAST_USE.lock().is_some_and(|t| t.elapsed() > IDLE) {
                    stop();
                }
            }
        });
    });
}

/// Собирает тело HTTP-ответа, присланное частями, и отдаёт готовые строки.
#[derive(Default)]
struct Body {
    raw: Vec<u8>,
    status: Option<u16>,
    chunked: bool,
    text: Vec<u8>,
}

impl Body {
    fn feed(&mut self, bytes: &[u8]) {
        self.raw.extend_from_slice(bytes);
        if self.status.is_none() {
            let Some(end) = self.raw.windows(4).position(|w| w == b"\r\n\r\n") else { return };
            let head = String::from_utf8_lossy(&self.raw[..end]).to_lowercase();
            self.status = Some(head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0));
            self.chunked = head.contains("transfer-encoding: chunked");
            self.raw.drain(..end + 4);
        }
        if !self.chunked {
            self.text.append(&mut self.raw);
            return;
        }
        while let Some(eol) = self.raw.windows(2).position(|w| w == b"\r\n") {
            let size = std::str::from_utf8(&self.raw[..eol])
                .ok()
                .and_then(|s| usize::from_str_radix(s.split(';').next()?.trim(), 16).ok())
                .unwrap_or(0);
            if size == 0 || self.raw.len() < eol + 2 + size + 2 {
                break;
            }
            self.text.extend_from_slice(&self.raw[eol + 2..eol + 2 + size]);
            self.raw.drain(..eol + 2 + size + 2);
        }
    }

    fn line(&mut self) -> Option<String> {
        let end = self.text.iter().position(|b| *b == b'\n')?;
        let line: Vec<u8> = self.text.drain(..=end).collect();
        Some(String::from_utf8_lossy(&line).trim().to_string())
    }
}

fn error_text(body: &str) -> String {
    let v: Value = serde_json::from_str(body.trim_start_matches("error: ")).unwrap_or_default();
    v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or(body).chars().take(300).collect()
}

pub fn generate(
    bin: &Path,
    cfg: &LlamaCliConfig,
    mut on_delta: Option<&mut dyn FnMut(&str)>,
    cancel: Option<&AtomicBool>,
) -> Result<Reply, String> {
    let _busy = BUSY.lock();
    *LAST_USE.lock() = Some(Instant::now());
    let mut reply = Reply { text: String::new(), cancelled: false, prompt_tokens: 0, completion_tokens: 0 };
    let Some((port, key)) = ready(bin, cfg, cancel)? else {
        reply.cancelled = true;
        return Ok(reply);
    };
    let mut body = json!({
        "prompt": cfg.prompt,
        "n_predict": cfg.max_tokens,
        "temperature": cfg.temperature.clamp(0.0, 2.0),
        "top_p": cfg.top_p.clamp(0.0, 1.0),
        "top_k": cfg.top_k,
        "repeat_penalty": cfg.repeat_penalty.clamp(1.0, 2.0),
        "seed": cfg.seed.max(-1),
        "stream": true,
        "cache_prompt": true,
    });
    if let Some(g) = &cfg.grammar {
        body["grammar"] = json!(g);
    }
    let link = request(port, &key, "POST /completion", &body.to_string()).map_err(|e| format!("нет связи: {e}"))?;
    let mut reader = link.try_clone().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let (mut http, mut raw, mut shown) = (Body::default(), String::new(), String::new());
    let (mut finished, mut failure) = (false, String::new());
    'read: loop {
        if stopped(cancel) {
            reply.cancelled = true;
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(bytes) => http.feed(&bytes),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        while http.status == Some(200) {
            let Some(line) = http.line() else { break };
            if line.starts_with("error:") {
                failure = error_text(&line);
                break 'read;
            }
            let Some(event) = line.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d).ok()) else {
                continue;
            };
            if !event["error"].is_null() {
                failure = error_text(&event.to_string());
                break 'read;
            }
            raw.push_str(event["content"].as_str().unwrap_or(""));
            reply.completion_tokens += 1;
            if crate::llm_sanitize::generation_should_stop(&raw) {
                finished = true;
                break 'read;
            }
            let (delta, now) = crate::llm_sanitize::stream_delta_since(&shown, &raw);
            shown = now;
            if let Some(cb) = on_delta.as_mut().filter(|_| !delta.is_empty()) {
                cb(&delta);
            }
            if event["stop"] == true {
                let count = |k: &str| event[k].as_u64().map(|n| n as u32);
                reply.prompt_tokens = count("tokens_evaluated").unwrap_or(0);
                reply.completion_tokens = count("tokens_predicted").unwrap_or(reply.completion_tokens);
                finished = true;
                break 'read;
            }
        }
    }
    // Закрытое соединение останавливает генерацию на сервере.
    let _ = link.shutdown(Shutdown::Both);
    *LAST_USE.lock() = Some(Instant::now());

    if reply.prompt_tokens == 0 {
        reply.prompt_tokens = crate::memory::estimate_tokens(&cfg.prompt);
    }
    reply.text = crate::llm_sanitize::sanitize_llm_output(&raw);
    if !reply.cancelled && !finished {
        if failure.is_empty() {
            failure = match http.status {
                Some(200) | None => "соединение прервалось".into(),
                Some(code) => format!("код {code}: {}", error_text(&String::from_utf8_lossy(&http.text))),
            };
        }
        return Err(failure);
    }
    if reply.text.is_empty() && !reply.cancelled {
        return Err("модель не вернула текст".into());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_reply_split_anywhere_is_read() {
        let event = "data: {\"content\":\"Привет\"}\n\n";
        let raw = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{event}\r\n{:x}\r\n{event}\r\n0\r\n\r\n",
            event.len(),
            event.len()
        );
        for step in [1, 7, 1000] {
            let mut b = Body::default();
            raw.as_bytes().chunks(step).for_each(|c| b.feed(c));
            let lines: Vec<String> = std::iter::from_fn(|| b.line()).filter(|l| !l.is_empty()).collect();
            assert_eq!((b.status, lines), (Some(200), vec![event.trim().to_string(); 2]), "{step}");
        }
    }

    #[test]
    fn plain_error_reply_is_explained() {
        let mut b = Body::default();
        b.feed(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 40\r\n\r\n{\"error\":{\"code\":400,\"message\":\"too long\"}}");
        assert_eq!((b.status, error_text(&String::from_utf8_lossy(&b.text)).as_str()), (Some(400), "too long"));
    }

    #[test]
    fn restart_only_when_launch_changes() {
        let cfg = |temperature, n_ctx| LlamaCliConfig {
            model_path: "m.gguf".into(), prompt: "p".into(), temperature, max_tokens: 1, top_p: 1.0, top_k: 1,
            repeat_penalty: 1.0, seed: 1, n_ctx, batch_size: 512, threads: 4, gpu_layers: 0, mlock: false,
            mmap: true, kv_offload: true, grammar: None,
        };
        assert_eq!(launch_args(&cfg(0.1, 4096)), launch_args(&cfg(0.9, 4096)));
        assert_ne!(launch_args(&cfg(0.1, 4096)), launch_args(&cfg(0.1, 8192)));
    }
}
