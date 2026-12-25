//! Файлы агентов: только внутри рабочей папки, выбранной для чата.

use std::fs;
use std::path::{Component, Path, PathBuf};

fn resolve(workspace: &str, rel: &str) -> Result<PathBuf, String> {
    let root = Path::new(workspace.trim());
    if !root.is_absolute() {
        return Err("Рабочая папка чата не задана".into());
    }
    let root = fs::canonicalize(root).map_err(|e| format!("Рабочая папка недоступна: {e}"))?;
    let mut target = root.clone();
    for part in Path::new(rel.trim()).components() {
        match part {
            // Двоеточие в Windows открывает скрытый поток файла.
            Component::Normal(p) if !p.to_string_lossy().contains(':') => target.push(p),
            Component::CurDir => {}
            _ => return Err("Путь должен быть относительным и внутри рабочей папки".into()),
        }
    }
    // Ссылка внутри папки может вести наружу, поэтому проверяется
    // настоящий путь ближайшей существующей части.
    let existing = target
        .ancestors()
        .find(|p| fs::symlink_metadata(p).is_ok())
        .unwrap_or(&root);
    let real = fs::canonicalize(existing).map_err(|e| format!("Путь недоступен: {e}"))?;
    if !real.starts_with(&root) {
        return Err("Доступ только внутри рабочей папки чата".into());
    }
    Ok(target)
}

pub fn read_file(workspace: &str, rel: &str, max_bytes: u64) -> Result<String, String> {
    let path = resolve(workspace, rel)?;
    let meta = fs::metadata(&path).map_err(|_| format!("Файла «{rel}» нет"))?;
    if !meta.is_file() {
        return Err(format!("«{rel}» — не файл"));
    }
    if meta.len() > max_bytes {
        return Err(format!("Файл больше {} КБ", max_bytes / 1024));
    }
    let data = fs::read(&path).map_err(|e| e.to_string())?;
    String::from_utf8(data).map_err(|_| "Файл не в кодировке UTF-8".into())
}

/// Записывает файл. Прежняя версия остаётся рядом с окончанием `.bak`.
pub fn write_file(workspace: &str, rel: &str, content: &str) -> Result<String, String> {
    let path = resolve(workspace, rel)?;
    if path.is_dir() || path.file_name().is_none() || resolve(workspace, ".")? == path {
        return Err("Укажите имя файла".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let mut bak = path.clone().into_os_string();
        bak.push(".bak");
        fs::copy(&path, &bak).map_err(|e| format!("копия прежнего файла не создана: {e}"))?;
    }
    crate::app_paths::write_atomic(&path, content.as_bytes())?;
    Ok(format!("Записано: {rel}, {} байт", content.len()))
}

pub fn list_dir(workspace: &str, rel: &str) -> Result<Vec<String>, String> {
    let path = resolve(workspace, rel)?;
    let entries = fs::read_dir(&path).map_err(|_| format!("Папки «{rel}» нет"))?;
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| {
            let dir = e.file_type().is_ok_and(|t| t.is_dir());
            format!("{}{}", e.file_name().to_string_lossy(), if dir { "/" } else { "" })
        })
        .collect();
    names.sort();
    names.truncate(500);
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_stay_inside_workspace() {
        let base = std::env::temp_dir().join(format!("silenium-test-{}", uuid::Uuid::new_v4()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        fs::write(base.join("secret.txt"), "x").unwrap();
        let w = ws.to_str().unwrap();

        write_file(w, "src/a.txt", "раз").unwrap();
        write_file(w, "src/a.txt", "два").unwrap();
        assert_eq!(read_file(w, "src/a.txt", 1000).unwrap(), "два");
        assert_eq!(read_file(w, "src/a.txt.bak", 1000).unwrap(), "раз");
        assert_eq!(list_dir(w, "").unwrap(), ["src/"]);
        assert!(read_file(w, "src/a.txt", 2).is_err());
        for bad in ["../secret.txt", "src/../../secret.txt", "/etc/passwd", "C:\\Windows\\x", "a:b", ".", ""] {
            assert!(write_file(w, bad, "x").is_err(), "{bad}");
        }

        // Папка-ссылка наружу: новый файл через неё создавать тоже нельзя.
        let link = ws.join("out");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&base, &link).unwrap();
        #[cfg(windows)]
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&base)
            .output()
            .unwrap();
        assert!(link.exists());
        assert!(read_file(w, "out/secret.txt", 1000).is_err());
        assert!(write_file(w, "out/new.txt", "x").is_err());

        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }
}
