use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::settings::DeviceSettings;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    pub camera_available: bool,
    pub microphone_available: bool,
    pub screen_capture_available: bool,
    pub ocr_available: bool,
    pub stt_available: bool,
    /// Камера и микрофон доступны программе напрямую (только Linux с ffmpeg).
    /// На остальных системах их снимает само окно чата.
    pub native_media: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureResult {
    pub success: bool,
    pub message: String,
    pub data_base64: Option<String>,
    pub mime_type: Option<String>,
    pub text: Option<String>,
}

impl CaptureResult {
    fn error(message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: message.into(),
            data_base64: None,
            mime_type: None,
            text: None,
        }
    }

    fn media(message: String, data: &[u8], mime: &str, text: Option<String>) -> Self {
        Self {
            success: true,
            message,
            data_base64: Some(B64.encode(data)),
            mime_type: Some(mime.into()),
            text,
        }
    }
}

pub fn get_status(s: &DeviceSettings) -> DeviceStatus {
    DeviceStatus {
        camera_available: s.camera_enabled,
        microphone_available: s.microphone_enabled,
        screen_capture_available: s.screen_capture_enabled && screen_capture_supported(),
        ocr_available: in_path("tesseract"),
        stt_available: whisper_program().is_some(),
        native_media: cfg!(target_os = "linux") && in_path("ffmpeg"),
    }
}

pub fn capture_screen(s: &DeviceSettings, force_ocr: bool) -> CaptureResult {
    if !s.screen_capture_enabled {
        return CaptureResult::error("Захват экрана отключён: Настройки → Права");
    }
    let png = match capture_png() {
        Ok(png) => png,
        Err(e) => return CaptureResult::error(format!("Ошибка захвата экрана: {e}")),
    };
    let mut message = format!("Снимок экрана: {} КБ", png.len() / 1024);
    let mut text = None;
    if s.ocr_on_images || force_ocr {
        match ocr_image(&png) {
            Ok(t) if t.is_empty() => message.push_str(" | текст не найден"),
            Ok(t) => {
                message.push_str(&format!(" | распознано символов: {}", t.chars().count()));
                text = Some(t);
            }
            Err(e) => message.push_str(&format!(" | {e}")),
        }
    }
    CaptureResult::media(message, &png, "image/png", text)
}

pub fn capture_audio(s: &DeviceSettings, force_text: bool) -> CaptureResult {
    if !s.microphone_enabled {
        return CaptureResult::error("Микрофон отключён: Настройки → Права");
    }
    let wav = match record_wav(3) {
        Ok(wav) => wav,
        Err(e) => return CaptureResult::error(e),
    };
    let mut message = format!("Записано 3 с звука, {} КБ", wav.len() / 1024);
    let mut text = None;
    if s.transcribe_audio || force_text {
        match transcribe(&wav, "audio.wav") {
            Ok(t) => text = Some(t).filter(|t| !t.is_empty()),
            Err(e) => message.push_str(&format!(" | {e}")),
        }
    }
    CaptureResult::media(message, &wav, "audio/wav", text)
}

pub fn capture_camera(s: &DeviceSettings) -> CaptureResult {
    if !s.camera_enabled {
        return CaptureResult::error("Камера отключена: Настройки → Права");
    }
    match camera_jpeg() {
        Ok(jpg) => CaptureResult::media(
            format!("Кадр камеры: {} КБ", jpg.len() / 1024),
            &jpg,
            "image/jpeg",
            None,
        ),
        Err(e) => CaptureResult::error(e),
    }
}

/// Временный файл с непредсказуемым именем; удаляется сам.
struct Temp(PathBuf);

impl Temp {
    fn new(ext: &str) -> Self {
        Self(std::env::temp_dir().join(format!("silenium-{}.{ext}", uuid::Uuid::new_v4())))
    }

    fn with(ext: &str, data: &[u8]) -> Result<Self, String> {
        let t = Self::new(ext);
        std::fs::write(&t.0, data).map_err(|e| format!("временный файл: {e}"))?;
        Ok(t)
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0)
            .ok()
            .filter(|d| d.len() > 64)
            .ok_or_else(|| "программа не создала файл".into())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Запускает программу и возвращает её вывод; при ошибке — последнюю строку сообщения.
fn run(cmd: &mut Command) -> Result<String, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.output().map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let line = err.lines().rev().find(|l| !l.trim().is_empty());
    Err(format!("{name}: {}", line.unwrap_or("ошибка без описания").trim()))
}

fn in_path(program: &str) -> bool {
    find_in_path(program).is_some()
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

#[cfg(not(any(windows, target_os = "macos")))]
const SCREEN_TOOLS: [&str; 4] = ["grim", "scrot", "gnome-screenshot", "import"];

fn screen_capture_supported() -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    return true;
    #[cfg(not(any(windows, target_os = "macos")))]
    return SCREEN_TOOLS.iter().any(|t| in_path(t));
}

#[cfg(windows)]
fn capture_png() -> Result<Vec<u8>, String> {
    // Путь передаётся через переменную окружения, поэтому кавычки в нём не страшны.
    const SCRIPT: &str = "$ErrorActionPreference='Stop';\
        Add-Type -AssemblyName System.Windows.Forms,System.Drawing;\
        Add-Type -Name D -Namespace S -MemberDefinition '[DllImport(\"user32.dll\")] public static extern bool SetProcessDPIAware();';\
        [void][S.D]::SetProcessDPIAware();\
        $r=[System.Windows.Forms.SystemInformation]::VirtualScreen;\
        $b=New-Object System.Drawing.Bitmap $r.Width,$r.Height;\
        $g=[System.Drawing.Graphics]::FromImage($b);\
        $g.CopyFromScreen($r.Location,[System.Drawing.Point]::Empty,$r.Size);\
        $b.Save($env:SILENIUM_SHOT,[System.Drawing.Imaging.ImageFormat]::Png)";
    let file = Temp::new("png");
    run(command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("SILENIUM_SHOT", &file.0))?;
    file.read()
}

#[cfg(target_os = "macos")]
fn capture_png() -> Result<Vec<u8>, String> {
    let file = Temp::new("png");
    run(command("screencapture").arg("-x").arg(&file.0))?;
    file.read()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn capture_png() -> Result<Vec<u8>, String> {
    let mut last = "нужна одна из программ: grim, scrot, gnome-screenshot, import".to_string();
    for tool in SCREEN_TOOLS.iter().filter(|t| in_path(t)) {
        let file = Temp::new("png");
        let mut cmd = command(tool);
        match *tool {
            "gnome-screenshot" => cmd.arg("-f"),
            "import" => cmd.args(["-window", "root"]),
            _ => &mut cmd,
        };
        match run(cmd.arg(&file.0)).and_then(|_| file.read()) {
            Ok(png) => return Ok(png),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn ocr_image(image: &[u8]) -> Result<String, String> {
    if !in_path("tesseract") {
        return Err("для распознавания текста установите Tesseract OCR".into());
    }
    let file = Temp::with("img", image)?;
    let ocr = |langs: &str| {
        run(command("tesseract").arg(&file.0).args(["stdout", "-l", langs]))
    };
    // Русский пакет ставится отдельно; без него работает английский.
    ocr("rus+eng").or_else(|_| ocr("eng"))
}

fn whisper_program() -> Option<&'static str> {
    ["whisper", "whisper-cli"].into_iter().find(|p| in_path(p))
}

/// Модель whisper.cpp: переменная `WHISPER_MODEL` или `whisper.bin` в папке моделей.
fn whisper_cpp_model() -> Result<PathBuf, String> {
    let path = std::env::var_os("WHISPER_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::inference::models_directory().join("whisper.bin"));
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("whisper-cli: положите модель в {}", path.display()))
    }
}

pub fn transcribe(audio: &[u8], name: &str) -> Result<String, String> {
    let program = whisper_program().ok_or("для расшифровки речи установите whisper")?;
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("wav");
    let source = Temp::with(ext, audio)?;
    let text = Temp(source.0.with_extension("txt"));
    if program == "whisper" {
        run(command("whisper")
            .arg(&source.0)
            .args(["--model", "base", "--output_format", "txt", "--output_dir"])
            .arg(std::env::temp_dir()))?;
    } else {
        let model = whisper_cpp_model()?;
        // whisper.cpp надёжно читает только WAV 16 кГц.
        let wav = Temp::new("wav");
        run(command("ffmpeg")
            .args(["-y", "-i"])
            .arg(&source.0)
            .args(["-ac", "1", "-ar", "16000"])
            .arg(&wav.0))?;
        run(command("whisper-cli")
            .arg("-m")
            .arg(model)
            .arg("-f")
            .arg(&wav.0)
            .args(["-l", "auto", "-otxt", "-of"])
            .arg(source.0.with_extension("")))?;
    }
    std::fs::read_to_string(&text.0)
        .map(|t| t.trim().to_string())
        .map_err(|e| format!("{program}: нет результата ({e})"))
}

#[cfg(target_os = "linux")]
fn record_wav(seconds: u32) -> Result<Vec<u8>, String> {
    let file = Temp::new("wav");
    let secs = seconds.to_string();
    run(command("ffmpeg")
        .args(["-y", "-f", "alsa", "-i", "default", "-t", &secs, "-ac", "1", "-ar", "16000"])
        .arg(&file.0))
    .or_else(|_| run(command("arecord").args(["-q", "-d", &secs, "-f", "cd"]).arg(&file.0)))?;
    file.read()
}

#[cfg(target_os = "linux")]
fn camera_jpeg() -> Result<Vec<u8>, String> {
    let file = Temp::new("jpg");
    run(command("ffmpeg")
        .args(["-y", "-f", "v4l2", "-i", "/dev/video0", "-frames:v", "1", "-q:v", "2"])
        .arg(&file.0))?;
    file.read()
}

#[cfg(not(target_os = "linux"))]
fn record_wav(_seconds: u32) -> Result<Vec<u8>, String> {
    Err("На этой системе голос записывает кнопка 🎤 в чате".into())
}

#[cfg(not(target_os = "linux"))]
fn camera_jpeg() -> Result<Vec<u8>, String> {
    Err("На этой системе снимок делает кнопка 📷 в чате".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_devices_are_not_touched() {
        let s = DeviceSettings::default();
        assert!(!capture_screen(&s, true).success);
        assert!(!capture_audio(&s, true).success);
        assert!(!capture_camera(&s).success);
    }

    #[test]
    #[ignore = "снимает экран"]
    fn live_screenshot() {
        let png = capture_png().unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
