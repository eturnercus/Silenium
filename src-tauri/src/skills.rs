//! Скилы: папки с файлом SKILL.md, который объясняет модели, как делать определённую работу.
//!
//! Формат обычный для ассистентов: в шапке между `---` стоят `name` и `description`,
//! ниже идут инструкции. Рядом могут лежать справочные файлы. Скил только добавляет
//! текст в подсказку: прав, инструментов и запуска программ он не даёт.

use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::app_paths::write_atomic;

const MAIN_FILE: &str = "SKILL.md";
const MAX_MAIN_BYTES: u64 = 200_000;
const MAX_FILES: usize = 100;
const MAX_TOTAL_BYTES: u64 = 5_000_000;
/// Сколько символов инструкций попадает в подсказку: от одного скила и от всех вместе.
const MAX_PROMPT_CHARS: usize = 6_000;
const MAX_PROMPT_TOTAL: usize = 12_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    /// Справочные файлы рядом с SKILL.md.
    pub files: Vec<String>,
    /// Инструкции длиннее, чем помещается в подсказку.
    pub truncated: bool,
}

pub fn root() -> PathBuf {
    crate::app_paths::app_data_dir().join("skills")
}

struct Parsed {
    name: String,
    description: String,
    /// Остальные строки шапки: при правке скила они сохраняются.
    extra: String,
    body: String,
}

fn parse(text: &str) -> Parsed {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut out = Parsed {
        name: String::new(),
        description: String::new(),
        extra: String::new(),
        body: text.trim().to_string(),
    };
    let Some((head, body)) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n").or_else(|| rest.strip_suffix("\n---").map(|h| (h, ""))))
    else {
        return out;
    };
    out.body = body.trim().to_string();

    let mut lines = head.lines().peekable();
    while let Some(line) = lines.next() {
        let mut block = Vec::new();
        while let Some(next) = lines.next_if(|l| l.starts_with([' ', '\t'])) {
            block.push(next);
        }
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        let target = match key.trim() {
            "name" => &mut out.name,
            "description" => &mut out.description,
            _ => {
                for l in std::iter::once(line).chain(block) {
                    out.extra.push_str(l);
                    out.extra.push('\n');
                }
                continue;
            }
        };
        let first = value.trim();
        // «>» и «|» в YAML означают, что текст идёт на следующих строках.
        let first = if first.starts_with(['>', '|']) { "" } else { first };
        let whole = std::iter::once(first)
            .chain(block.iter().map(|l| l.trim()))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        *target = unquote(&whole);
    }
    out
}

fn unquote(s: &str) -> String {
    if let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    match s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => s.to_string(),
    }
}

fn quote(s: &str) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("\"{}\"", one_line.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Имя папки из названия. Буквы любого алфавита остаются.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.chars().count() >= 50 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    // Windows не даёт создать папку с именем устройства.
    let device = matches!(out.as_str(), "con" | "prn" | "aux" | "nul")
        || (out.len() == 4 && (out.starts_with("com") || out.starts_with("lpt")));
    if out.is_empty() || device { format!("skill-{out}").trim_end_matches('-').into() } else { out }
}

fn free_id(root: &Path, name: &str) -> String {
    let base = slug(name);
    (1..)
        .map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") })
        .find(|id| !root.join(id).exists())
        .unwrap()
}

/// Папка скила. Номер приходит из окна, поэтому выйти за пределы `root` он не должен.
fn dir_of(root: &Path, id: &str) -> Result<PathBuf, String> {
    let mut parts = Path::new(id).components();
    let single = matches!((parts.next(), parts.next()), (Some(Component::Normal(p)), None) if p == id);
    if !single || id.contains(':') {
        return Err("Неверное имя скила".into());
    }
    let dir = root.join(id);
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("Скил не найден".into());
    }
    Ok(dir)
}

fn read_main(path: &Path) -> Result<Parsed, String> {
    let meta = fs::metadata(path).map_err(|_| format!("Нет файла {MAIN_FILE}"))?;
    if meta.len() > MAX_MAIN_BYTES {
        return Err(format!("{MAIN_FILE} больше {} КБ", MAX_MAIN_BYTES / 1000));
    }
    let text = fs::read_to_string(path).map_err(|_| format!("{MAIN_FILE} не читается как текст UTF-8"))?;
    let parsed = parse(&text);
    if parsed.body.is_empty() {
        return Err("В скиле нет инструкций".into());
    }
    Ok(parsed)
}

/// Обычные файлы папки, кроме скрытых и ссылок. Пути относительные, через «/».
fn walk(dir: &Path) -> Result<Vec<(String, u64)>, String> {
    let mut found = Vec::new();
    let mut queue = vec![(dir.to_path_buf(), String::new(), 0)];
    while let Some((path, prefix, depth)) = queue.pop() {
        for entry in fs::read_dir(&path).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if depth < 5 {
                    queue.push((entry.path(), format!("{prefix}{name}/"), depth + 1));
                }
            } else if kind.is_file() {
                found.push((format!("{prefix}{name}"), entry.metadata().map_or(0, |m| m.len())));
                if found.len() > MAX_FILES {
                    return Err(format!("В папке скила больше {MAX_FILES} файлов"));
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

fn load(root: &Path, id: &str) -> Result<Skill, String> {
    let dir = dir_of(root, id)?;
    let p = read_main(&dir.join(MAIN_FILE))?;
    Ok(Skill {
        name: if p.name.is_empty() { id.to_string() } else { p.name },
        id: id.to_string(),
        description: p.description,
        truncated: p.body.chars().count() > MAX_PROMPT_CHARS,
        instructions: p.body,
        files: walk(&dir)?.into_iter().map(|f| f.0).filter(|f| f != MAIN_FILE).collect(),
    })
}

/// Все исправные скилы по алфавиту. Папку без SKILL.md список пропускает.
pub fn list(root: &Path) -> Vec<Skill> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    let mut all: Vec<Skill> = entries
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().to_string();
            load(root, &id)
                .inspect_err(|why| tracing::warn!("скил «{id}» пропущен: {why}"))
                .ok()
        })
        .collect();
    all.sort_by_key(|s| s.name.to_lowercase());
    all
}

/// Создаёт скил или, если передан `id`, правит существующий.
pub fn save(
    root: &Path,
    id: Option<&str>,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<Skill, String> {
    let (name, body) = (name.trim(), instructions.trim());
    if name.is_empty() || body.is_empty() {
        return Err("Нужны название и инструкции".into());
    }
    let (id, extra) = match id {
        Some(id) => {
            let old = read_main(&dir_of(root, id)?.join(MAIN_FILE));
            (id.to_string(), old.map(|p| p.extra).unwrap_or_default())
        }
        None => (free_id(root, name), String::new()),
    };
    let text = format!(
        "---\nname: {}\ndescription: {}\n{extra}---\n\n{body}\n",
        quote(name),
        quote(description)
    );
    if text.len() as u64 > MAX_MAIN_BYTES {
        return Err(format!("Инструкции больше {} КБ", MAX_MAIN_BYTES / 1000));
    }
    fs::create_dir_all(root.join(&id)).map_err(|e| e.to_string())?;
    write_atomic(&root.join(&id).join(MAIN_FILE), text.as_bytes())?;
    load(root, &id)
}

/// Копирует к себе папку с SKILL.md или отдельный файл с инструкциями.
pub fn import(root: &Path, source: &Path) -> Result<Skill, String> {
    let is_main = source.file_name().is_some_and(|n| n.eq_ignore_ascii_case(MAIN_FILE));
    let folder = match source {
        s if s.is_dir() => Some(s),
        s if is_main => s.parent(),
        _ => None,
    };
    let main = if source.is_dir() { source.join(MAIN_FILE) } else { source.to_path_buf() };
    let parsed = read_main(&main)?;
    let fallback = folder.unwrap_or(source).file_stem().map(|s| s.to_string_lossy().to_string());
    let title = if parsed.name.is_empty() { fallback.unwrap_or_default() } else { parsed.name.clone() };

    let mut files = vec![(main, MAIN_FILE.to_string())];
    if let Some(dir) = folder {
        let all = walk(dir)?;
        if all.iter().map(|f| f.1).sum::<u64>() > MAX_TOTAL_BYTES {
            return Err(format!("Папка скила больше {} МБ", MAX_TOTAL_BYTES / 1_000_000));
        }
        files.extend(
            all.into_iter()
                .filter(|(f, _)| !f.eq_ignore_ascii_case(MAIN_FILE))
                .map(|(f, _)| (dir.join(&f), f)),
        );
    }

    let id = free_id(root, &title);
    let dir = root.join(&id);
    let copied = files.iter().try_for_each(|(from, to)| {
        let to = dir.join(to);
        fs::create_dir_all(to.parent().unwrap_or(&dir))?;
        fs::copy(from, to).map(|_| ())
    });
    let result = copied.map_err(|e| format!("Скил не скопирован: {e}")).and_then(|()| {
        // Без имени в шапке название берётся от файла или папки.
        if parsed.name.is_empty() {
            save(root, Some(&id), &title, &parsed.description, &parsed.body)
        } else {
            load(root, &id)
        }
    });
    if result.is_err() {
        // Папка новая, в ней только наши копии.
        let _ = fs::remove_dir_all(&dir);
    }
    result
}

pub fn delete(root: &Path, id: &str) -> Result<(), String> {
    fs::remove_dir_all(dir_of(root, id)?).map_err(|e| format!("Скил не удалён: {e}"))
}

fn cut(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

/// Подключённые скилы для подсказки. Удалённые с диска пропускаются.
pub fn active(root: &Path, ids: &[&str]) -> Vec<Skill> {
    let mut seen: Vec<&str> = Vec::new();
    for id in ids {
        if !seen.contains(id) {
            seen.push(id);
        }
    }
    seen.into_iter().filter_map(|id| load(root, id).ok()).collect()
}

/// Блоки подсказки. Когда общий предел исчерпан, от скила остаётся название с описанием.
pub fn prompt(skills: &[Skill], en: bool) -> Vec<String> {
    if skills.is_empty() {
        return Vec::new();
    }
    let mut left = MAX_PROMPT_TOTAL;
    let mut parts = vec![if en {
        "Follow these skills when they fit the task:".to_string()
    } else {
        "Применяй эти скилы, когда они подходят к задаче:".to_string()
    }];
    for s in skills {
        let body = cut(&s.instructions, MAX_PROMPT_CHARS.min(left));
        left = left.saturating_sub(body.chars().count());
        parts.push(format!("## {}\n{}\n{body}", s.name, s.description));
    }
    parts
}

/// Справочный файл подключённого скила: `файл` или `скил/файл`.
pub fn read_file(root: &Path, skills: &[Skill], path: &str) -> Result<String, String> {
    let wanted = path.trim().replace('\\', "/");
    let hit = skills.iter().find_map(|s| {
        let rel = wanted.strip_prefix(&format!("{}/", s.id)).unwrap_or(&wanted);
        s.files.iter().find(|f| *f == rel).map(|f| (s, f))
    });
    let (skill, file) = hit.ok_or("такого файла в скилах нет")?;
    let dir = dir_of(root, &skill.id)?;
    crate::agent_workspace::read_file(&dir.to_string_lossy(), file, 256_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("silenium-skills-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_common_headers() {
        let p = parse("\u{feff}---\r\nname: 'Bob''s skill'\r\ndescription: >-\r\n  Первая строка\r\n  вторая: часть\r\nlicense: MIT\r\n---\r\n# Шаги\r\n---\r\nконец");
        assert_eq!((p.name.as_str(), p.description.as_str()), ("Bob's skill", "Первая строка вторая: часть"));
        assert_eq!((p.extra.as_str(), p.body.as_str()), ("license: MIT\n", "# Шаги\n---\nконец"));
        let plain = parse("Просто текст");
        assert!(plain.name.is_empty() && plain.body == "Просто текст");
    }

    #[test]
    fn create_edit_delete() {
        let t = Tmp::new();
        let root = t.0.join("skills");
        assert!(list(&root).is_empty());
        let s = save(&root, None, "Разбор \"кода\"", "Когда просят\nпроверить", "Шаг 1").unwrap();
        assert_eq!((s.id.as_str(), s.name.as_str()), ("разбор-кода", "Разбор \"кода\""));
        assert_eq!(s.description, "Когда просят проверить");
        assert_eq!(save(&root, None, "Разбор кода", "", "x").unwrap().id, "разбор-кода-2");

        let main = root.join(&s.id).join(MAIN_FILE);
        let with_extra = fs::read_to_string(&main).unwrap().replacen("---\n", "---\nlicense: MIT\n", 1);
        fs::write(&main, with_extra).unwrap();
        assert_eq!(save(&root, Some(&s.id), "Новое", "", "Шаг 2").unwrap().instructions, "Шаг 2");
        assert!(fs::read_to_string(&main).unwrap().contains("license: MIT"));

        assert!(save(&root, None, " ", "", "x").is_err() && save(&root, None, "x", "", " ").is_err());
        assert_eq!(save(&root, None, "CON", "", "x").unwrap().id, "skill-con");
        delete(&root, &s.id).unwrap();
        assert_eq!(list(&root).len(), 2);
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        let t = Tmp::new();
        let root = t.0.join("skills");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(t.0.join("other")).unwrap();
        for bad in ["", ".", "..", "../other", "a/b", "C:\\Windows", "a:b", "./a"] {
            assert!(delete(&root, bad).is_err(), "{bad}");
        }
        assert!(t.0.join("other").exists() && root.exists());
    }

    #[test]
    fn import_copies_folder_or_file() {
        let t = Tmp::new();
        let root = t.0.join("skills");
        let src = t.0.join("my-skill");
        fs::create_dir_all(src.join("docs")).unwrap();
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::write(src.join(MAIN_FILE), "---\nname: Отчёт\ndescription: Пишет отчёты\n---\nСмотри docs/a.md").unwrap();
        fs::write(src.join("docs/a.md"), "образец").unwrap();
        fs::write(src.join(".git/config"), "x").unwrap();
        fs::write(t.0.join("secret.txt"), "x").unwrap();

        let s = import(&root, &src).unwrap();
        assert_eq!((s.id.as_str(), s.files.clone()), ("отчёт", vec!["docs/a.md".to_string()]));
        assert!(!root.join(&s.id).join(".git").exists());
        assert_eq!(import(&root, &src.join(MAIN_FILE)).unwrap().files.len(), 1);

        let on = active(&root, &["отчёт", "отчёт", "нет-такого"]);
        assert_eq!(on.len(), 1);
        assert_eq!(read_file(&root, &on, "docs/a.md").unwrap(), "образец");
        assert_eq!(read_file(&root, &on, "отчёт/docs/a.md").unwrap(), "образец");
        for bad in ["../../secret.txt", "SKILL.md", "docs"] {
            assert!(read_file(&root, &on, bad).is_err(), "{bad}");
        }

        let note = t.0.join("Советы.md");
        fs::write(&note, "Пиши коротко").unwrap();
        let s = import(&root, &note).unwrap();
        assert_eq!((s.name.as_str(), s.files.len()), ("Советы", 0));
        assert!(import(&root, &t.0).is_err());
    }

    #[test]
    fn prompt_is_limited() {
        let skill = |n: usize| Skill {
            id: n.to_string(),
            name: format!("S{n}"),
            description: "d".into(),
            instructions: "ы".repeat(50_000),
            files: vec![],
            truncated: true,
        };
        let text = prompt(&[skill(1), skill(2), skill(3)], false).join("\n");
        assert!(text.chars().count() < MAX_PROMPT_TOTAL + 200 && text.contains("## S3"));
        assert!(prompt(&[], true).is_empty());
    }
}
