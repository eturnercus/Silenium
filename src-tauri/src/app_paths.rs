use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "silenium";
const LEGACY_DIR: &str = "neuroforge";

/// Корневая папка данных приложения (`~/.local/share/silenium` на Linux, `%APPDATA%\silenium` на Windows).
/// `SILENIUM_DATA_DIR` переопределяет её — для тестов и переносной установки.
pub fn app_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SILENIUM_DATA_DIR").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).ok();
        return dir;
    }
    #[cfg(target_os = "android")]
    let base = android_files_dir();
    #[cfg(not(target_os = "android"))]
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let new_dir = base.join(APP_DIR);
    let legacy = base.join(LEGACY_DIR);
    if !new_dir.exists() && legacy.exists() {
        let _ = fs::rename(&legacy, &new_dir);
    }
    fs::create_dir_all(&new_dir).ok();
    new_dir
}

/// Личная папка приложения. Имя пакета совпадает с именем процесса, а номер пользователя — с началом uid.
#[cfg(target_os = "android")]
fn android_files_dir() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    let name = fs::read("/proc/self/cmdline").unwrap_or_default();
    let name = String::from_utf8_lossy(name.split(|b| *b == 0 || *b == b':').next().unwrap_or_default()).into_owned();
    let user = fs::metadata("/proc/self").map_or(0, |m| m.uid() / 100_000);
    PathBuf::from(format!("/data/user/{user}/{name}/files"))
}

/// Папка с программами внутри установленного приложения. Android запускает программы только оттуда.
#[cfg(target_os = "android")]
pub fn android_native_dir() -> Option<PathBuf> {
    let maps = fs::read_to_string("/proc/self/maps").ok()?;
    let lib = maps.lines().find_map(|l| l.find('/').map(|i| &l[i..]).filter(|p| p.ends_with("/libsilenium_lib.so")))?;
    Path::new(lib).parent().map(Path::to_path_buf)
}

/// Пишет во временный файл и переименовывает: сбой посреди записи не портит прежние данные.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("Не удалось записать {}: {e}", path.display()))
}

/// Откладывает нечитаемый файл в сторону, чтобы следующее сохранение его не затёрло.
pub fn preserve_unreadable(path: &Path) {
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let _ = fs::rename(path, path.with_extension(format!("unreadable-{stamp}")));
}
