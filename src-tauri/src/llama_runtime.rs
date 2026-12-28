use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlamaRuntimeStatus {
    pub embedded_available: bool,
    pub cli_path: Option<String>,
    pub cli_ready: bool,
    pub version: Option<String>,
    pub active_engine: String,
    pub message: String,
}

pub fn llama_cli_dir() -> PathBuf {
    let mut dir = crate::app_paths::app_data_dir();
    dir.push("llama-cli");
    fs::create_dir_all(&dir).ok();
    dir
}

/// В новых сборках llama.cpp разовый вывод делает `llama-completion`,
/// а `llama-cli` стал интерактивным чатом. В старых есть только `llama-cli`.
fn cli_binary_names() -> [&'static str; 2] {
    if cfg!(target_os = "android") {
        // Android распаковывает только файлы вида lib*.so.
        ["libllama-completion.so", "libllama-cli.so"]
    } else if cfg!(windows) {
        ["llama-completion.exe", "llama-cli.exe"]
    } else {
        ["llama-completion", "llama-cli"]
    }
}

fn cli_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    return crate::app_paths::android_native_dir().into_iter().collect();
    #[cfg(not(target_os = "android"))]
    desktop_cli_dirs()
}

#[cfg(not(target_os = "android"))]
fn desktop_cli_dirs() -> Vec<PathBuf> {
    let mut out = vec![llama_cli_dir()];
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        out.push(dir.join("llama"));
        out.push(dir.join("resources").join("llama"));
        // Пакет .deb кладёт ресурсы в /usr/lib/Silenium.
        out.push(dir.join("../lib/Silenium/llama"));
    }
    #[cfg(debug_assertions)]
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin").join("llama"));
    out
}

pub fn resolve_cli_binary() -> Option<PathBuf> {
    cli_dirs().into_iter().find_map(|d| {
        cli_binary_names().iter().map(|n| d.join(n)).find(|p| p.is_file())
    })
}

/// Сервер из того же набора. Из папки с одной только разовой программой он не найдётся.
pub fn resolve_server_binary() -> Option<PathBuf> {
    let name = if cfg!(target_os = "android") {
        "libllama-server.so"
    } else if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    cli_dirs().into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub fn embedded_available() -> bool {
    cfg!(feature = "embedded-llama")
}

pub fn runtime_status_for(settings: &crate::settings::AppSettings) -> LlamaRuntimeStatus {
    let cli_path = resolve_cli_binary().map(|p| p.to_string_lossy().to_string());
    let cli_ready = cli_path.is_some();
    let embedded = embedded_available();
    let version = read_sidecar_version();
    let (active_engine, message) = match (embedded, cli_ready, crate::settings_engine::prefers_cli(settings)) {
        (_, true, true) => ("llama_cli", "Работает внешний llama-cli."),
        (true, false, true) => (
            "silenium_core",
            "llama-cli не установлен, пока отвечает встроенный движок. Установите его ниже.",
        ),
        (true, _, false) => ("silenium_core", "Работает встроенный движок, llama-cli не нужен."),
        (false, true, false) => (
            "llama_cli",
            "Встроенного движка в этой сборке нет, работает llama-cli.",
        ),
        (false, false, _) => (
            "none",
            "Встроенного движка в этой сборке нет. Установите llama-cli, иначе модели не запустятся.",
        ),
    };

    LlamaRuntimeStatus {
        embedded_available: embedded,
        cli_path,
        cli_ready,
        version,
        active_engine: active_engine.into(),
        message: message.into(),
    }
}

fn read_sidecar_version() -> Option<String> {
    let dir = resolve_cli_binary()?.parent()?.to_path_buf();
    let tag = fs::read_to_string(dir.join("version.txt")).ok()?;
    Some(tag.trim().to_string()).filter(|t| !t.is_empty())
}

/// Архив для этой системы, который работает без отдельной установки CUDA или ROCm.
fn pick_asset<'a>(names: &[&'a str], prefer_gpu: bool) -> Option<&'a str> {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let (system, ext) = if cfg!(windows) {
        ("bin-win-", ".zip")
    } else if cfg!(target_os = "macos") {
        ("bin-macos-", ".tar.gz")
    } else {
        ("bin-ubuntu-", ".tar.gz")
    };
    let find = |variant: &str| {
        let tail = format!("{system}{variant}{arch}");
        names
            .iter()
            .copied()
            .find(|n| n.starts_with("llama-") && n.strip_suffix(ext).is_some_and(|n| n.ends_with(&tail)))
    };
    let cpu = || find("cpu-").or_else(|| find(""));
    if prefer_gpu { find("vulkan-").or_else(cpu) } else { cpu() }
}

pub async fn ensure_llama_cli(
    force: bool,
    settings: &crate::settings::AppSettings,
) -> Result<(), String> {
    if !force && resolve_cli_binary().is_some() {
        return Ok(());
    }
    if cfg!(target_os = "android") {
        return Err("На Android llama.cpp обновляется вместе с программой".into());
    }
    let prefer_gpu = settings.system.compute_device == "gpu";
    let client = crate::network::download_client(settings)?;

    // У «latest» нет готовых сборок, поэтому берём свежий выпуск, в котором нужный архив есть.
    let releases: Vec<serde_json::Value> = client
        .get("https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=15")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GitHub API: {e}"))?
        .json()
        .await
        .map_err(|e| format!("GitHub JSON: {e}"))?;
    let (tag, asset) = releases
        .iter()
        .find_map(|r| {
            let assets = r.get("assets")?.as_array()?;
            let names: Vec<&str> = assets.iter().filter_map(|a| a["name"].as_str()).collect();
            let name = pick_asset(&names, prefer_gpu)?;
            Some((r["tag_name"].as_str()?, assets.iter().find(|a| a["name"] == name)?))
        })
        .ok_or("Не найдена сборка llama.cpp для этой платформы.")?;
    let name = asset["name"].as_str().unwrap_or_default();
    let url = asset["browser_download_url"].as_str().ok_or("нет ссылки на архив")?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("GitHub не сообщил контрольную сумму архива — установка отменена")?;

    let tmp = llama_cli_dir().with_file_name("llama-cli-download");
    let _ = fs::remove_dir_all(&tmp);
    let result = async {
        let archive = tmp.join(name);
        let unpacked = tmp.join("files");
        fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        crate::network::download_file(&client, url, &archive, Some(sha256), &|_, _| {}).await?;
        extract_archive(&archive, &unpacked)?;
        let cli = find_cli_in_tree(&unpacked)
            .ok_or_else(|| format!("llama-cli не найден внутри {name}"))?;
        // Программе нужны соседние библиотеки (ggml, llama), поэтому ставится вся папка.
        let source = cli.parent().ok_or("неверный архив")?;
        let dest = llama_cli_dir();
        crate::llama_server::stop();
        fs::remove_dir_all(&dest).map_err(|e| format!("llama-cli занят: {e}"))?;
        fs::rename(source, &dest).map_err(|e| format!("Не удалось установить llama-cli: {e}"))?;
        fs::write(dest.join("version.txt"), tag).map_err(|e| e.to_string())
    }
    .await;
    let _ = fs::remove_dir_all(&tmp);
    result
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let name = archive
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if name.ends_with(".zip") {
        return extract_zip(archive, dest);
    }
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let status = Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(dest)
            .status()
            .map_err(|e| format!("tar: {e}"))?;
        if status.success() {
            return Ok(());
        }
        return Err("tar завершился с ошибкой".into());
    }
    Err(format!("Неподдерживаемый архив: {}", archive.display()))
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("zip: {e}"))?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let outpath = match file.enclosed_name() {
            Some(p) => dest.join(p),
            None => continue,
        };
        if file.name().ends_with('/') {
            fs::create_dir_all(&outpath).ok();
        } else {
            if let Some(parent) = outpath.parent() {
                fs::create_dir_all(parent).ok();
            }
            let mut outfile = fs::File::create(&outpath).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut outfile).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn find_cli_in_tree(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Some(p) = cli_binary_names().iter().map(|n| d.join(n)).find(|p| p.is_file()) {
            return Some(p);
        }
        stack.extend(
            fs::read_dir(&d)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir()),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn picks_self_contained_windows_archive() {
        let names = [
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            "llama-b1-bin-win-cuda-12.4-x64.zip",
            "llama-b1-bin-win-cpu-x64.zip",
            "llama-b1-bin-win-vulkan-x64.zip",
        ];
        assert_eq!(pick_asset(&names, false), Some(names[2]));
        assert_eq!(pick_asset(&names, true), Some(names[3]));
        assert_eq!(pick_asset(&["nightly-tag.txt"], true), None);
    }

    #[tokio::test]
    #[ignore = "скачивает llama.cpp (~30 МБ)"]
    async fn live_install() {
        let s = crate::settings::AppSettings::default();
        ensure_llama_cli(true, &s).await.unwrap();
        println!("{:?}", resolve_cli_binary().unwrap());
    }
}
