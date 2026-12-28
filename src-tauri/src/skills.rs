//! Скилы: папки с файлом SKILL.md, который объясняет модели, как делать определённую работу.
//!
//! Формат обычный для ассистентов: в шапке между `---` стоят `name` и `description`,
//! ниже идут инструкции. Рядом могут лежать справочные файлы. Скил только добавляет
//! текст в подсказку: прав, инструментов и запуска программ он не даёт.
//!
//! Модель может сама открыть скил и записать новый. Свои скилы она помечает строкой
//! `author: silenium-model` и переписывать может только их.

use serde::Serialize;
use std::fs;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::app_paths::write_atomic;

const MAIN_FILE: &str = "SKILL.md";
const MAX_MAIN_BYTES: u64 = 200_000;
const MAX_FILES: usize = 100;
const MAX_TOTAL_BYTES: u64 = 5_000_000;
/// Сколько символов инструкций попадает в подсказку: от одного скила и от всех вместе.
const MAX_PROMPT_CHARS: usize = 6_000;
const MAX_PROMPT_TOTAL: usize = 12_000;
const MODEL_MARK: &str = "author: silenium-model";
/// Больше скилов модель сама не создаёт: список должен оставаться обозримым.
const MAX_BY_MODEL: usize = 50;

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
    /// Скил написала модель, и человек его ещё не правил.
    pub by_model: bool,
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

fn is_by_model(extra: &str) -> bool {
    extra.lines().any(|l| l.trim() == MODEL_MARK)
}

fn load(root: &Path, id: &str) -> Result<Skill, String> {
    let dir = dir_of(root, id)?;
    let p = read_main(&dir.join(MAIN_FILE))?;
    Ok(Skill {
        name: if p.name.is_empty() { id.to_string() } else { p.name },
        id: id.to_string(),
        description: p.description,
        by_model: is_by_model(&p.extra),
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

/// Создаёт скил или, если передан `id`, правит существующий. После правки человеком
/// скил считается его собственным.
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
            let extra = old.map(|p| p.extra).unwrap_or_default();
            let kept = extra.lines().filter(|l| l.trim() != MODEL_MARK).map(|l| format!("{l}\n"));
            (id.to_string(), kept.collect())
        }
        None => (free_id(root, name), String::new()),
    };
    write(root, &id, name, description, &extra, body)
}

/// Скил от модели. Свой прежний скил с тем же названием она обновляет, чужой не трогает.
pub fn save_by_model(root: &Path, name: &str, description: &str, instructions: &str) -> Result<Skill, String> {
    let name = cut(name.trim().trim_matches(['"', '«', '»', '*', '#', ' ']), 80);
    let body = cut(instructions.trim(), MAX_PROMPT_CHARS);
    if name.is_empty() || body.chars().count() < 15 {
        return Err("нужны название и понятные инструкции".into());
    }
    let all = list(root);
    let own = all.iter().find(|s| s.by_model && slug(&s.name) == slug(&name));
    if own.is_none() && all.iter().filter(|s| s.by_model).count() >= MAX_BY_MODEL {
        return Err(format!("модель уже записала {MAX_BY_MODEL} скилов, удалите лишние"));
    }
    let id = own.map_or_else(|| free_id(root, &name), |s| s.id.clone());
    write(root, &id, &name, &cut(description.trim(), 300), &format!("{MODEL_MARK}\n"), &body)
}

fn write(root: &Path, id: &str, name: &str, description: &str, extra: &str, body: &str) -> Result<Skill, String> {
    let text = format!(
        "---\nname: {}\ndescription: {}\n{extra}---\n\n{body}\n",
        quote(name),
        quote(description)
    );
    if text.len() as u64 > MAX_MAIN_BYTES {
        return Err(format!("Инструкции больше {} КБ", MAX_MAIN_BYTES / 1000));
    }
    fs::create_dir_all(root.join(id)).map_err(|e| e.to_string())?;
    write_atomic(&root.join(id).join(MAIN_FILE), text.as_bytes())?;
    load(root, id)
}

/// Начала значимых слов: так «отчёт» находит «отчёта» без словаря.
fn stems(text: &str) -> HashSet<String> {
    const COMMON: &[&str] = &[
        "когда", "нужно", "нужен", "нужна", "просят", "проси", "польз", "чтобы", "напиш", "сдела", "сделат",
        "делат", "помог", "можно", "какой", "какие", "котор", "этого", "этот", "скил", "скилл", "для",
        "when", "user", "asks", "asked", "need", "needs", "with", "that", "this", "write", "make", "help",
        "from", "your", "skill", "using", "what", "into",
    ];
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(|w| w.chars().take(5).collect::<String>())
        .filter(|w| !COMMON.iter().any(|c| c.chars().take(5).eq(w.chars())))
        .collect()
}

/// Скилы, которые явно подходят к сообщению: названы в нём или совпали хотя бы два слова.
/// Небольшие модели открывают скилы сами через раз, поэтому очевидное подбирает программа.
pub fn pick(all: &[Skill], message: &str) -> Vec<Skill> {
    let said = stems(message);
    let mut hits: Vec<(usize, &Skill)> = all
        .iter()
        .filter_map(|s| {
            let name = stems(&s.name);
            let common = stems(&format!("{} {}", s.name, s.description)).intersection(&said).count();
            let named = !name.is_empty() && name.is_subset(&said);
            (named || common >= 2).then_some((common + if named { 10 } else { 0 }, s))
        })
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().take(2).map(|h| h.1.clone()).collect()
}

/// Есть ли у скила общее слово с задачей. Небольшая модель открывает всё, что видит в списке,
/// поэтому далёкие от задачи скилы ей не показываются.
pub fn is_near(s: &Skill, message: &str) -> bool {
    !stems(&format!("{} {}", s.name, s.description)).is_disjoint(&stems(message))
}

/// Скил по названию, которое написала модель.
pub fn find<'a>(all: &'a [Skill], name: &str) -> Option<&'a Skill> {
    let wanted = slug(name);
    all.iter().find(|s| s.id == name.trim() || slug(&s.name) == wanted)
}

/// Список для подсказки: название и когда применять.
pub fn catalog(all: &[Skill], en: bool) -> String {
    let title = if en {
        "Skills you can open with skill_use (open one before a task it fits):"
    } else {
        "Скилы, которые можно открыть через skill_use (открой перед задачей, к которой скил подходит):"
    };
    let lines = all.iter().take(30).map(|s| format!("\n- {}: {}", s.name, cut(&s.description, 160)));
    format!("{title}{}", lines.collect::<String>())
}

/// Ответ на skill_use: сами инструкции и список справочных файлов.
pub fn opened(s: &Skill, en: bool) -> String {
    let body = cut(&s.instructions, MAX_PROMPT_CHARS);
    let files = match (s.files.is_empty(), en) {
        (true, _) => String::new(),
        (_, true) => format!("\n\nFiles (skill_file tool): {}", s.files.join(", ")),
        (_, false) => format!("\n\nФайлы (инструмент skill_file): {}", s.files.join(", ")),
    };
    if en {
        format!("Skill \"{}\":\n{body}{files}\n\nNow do the user's task following this skill.", s.name)
    } else {
        format!("Скил «{}»:\n{body}{files}\n\nТеперь выполни задачу пользователя по этому скилу.", s.name)
    }
}

/// Пользователь прямо просит создать скил, а не применить его.
pub fn wants_new(message: &str) -> bool {
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:^|[^\p{L}])(?:созда(?:й|йте|ть)|напиш(?:и|ите)|написать|сдела(?:й|йте|ть)|состав(?:ь|ьте|ить)|придума(?:й|йте|ть)|сохрани(?:те|ть)?|запиши(?:те)?|добав(?:ь|ьте|ить)|create|make|write|save|draft|add)[^\p{L}][^.!?\n]{0,60}?(?:скилл?|skill)(?:$|[^\p{L}])",
        )
        .expect("регулярное выражение")
    });
    static USE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)примен|использу|с помощью|через скил|\busing\b|\bwith (?:the|my)\b|\bvia\b").expect("регулярное выражение")
    });
    ASK.find(message).is_some_and(|m| !USE.is_match(m.as_str()))
}

/// Просьба запомнить способ работы: повод записать скил и для небольшой модели.
pub fn worth_keeping(message: &str) -> bool {
    static KEEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)запомни|на будущее|впредь|отныне|(?:теперь|пиши|делай|отвечай) всегда|всегда (?:пиши|делай|отвечай)|каждый раз|remember|from now on|in (?:the )?future|every time|always (?:write|answer|reply|use|do)")
            .expect("регулярное выражение")
    });
    KEEP.is_match(message)
}

/// Просьба запомнить, как писать или отвечать. «Запомни, меня зовут Аня» сюда не относится: это для памяти.
pub fn is_lasting_rule(message: &str) -> bool {
    static HOW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[^\p{L}])(?:пиши|пишите|делай|делайте|отвечай|отвечайте|используй|оформляй|начинай|заканчивай|write|answer|reply|respond|format|start|end|use)(?:$|[^\p{L}])")
            .expect("регулярное выражение")
    });
    worth_keeping(message) && HOW.is_match(message)
}

/// Язык скила — язык просьбы, а не интерфейса.
pub fn in_english(message: &str, default: bool) -> bool {
    let has = |f: fn(char) -> bool| message.chars().any(f);
    match (has(|c| ('а'..='я').contains(&c) || ('А'..='Я').contains(&c)), has(|c| c.is_ascii_alphabetic())) {
        (true, _) => false,
        (false, true) => true,
        _ => default,
    }
}

/// Просьба про сказанное раньше: «сохрани это как скил».
pub fn refers_back(message: &str) -> bool {
    message
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| ["это", "этого", "этот", "эту", "выше", "предыдущий", "this", "that", "above"].contains(&w))
}

/// Диалог, в котором модель пишет скил. Образцы идут отдельными репликами: без них небольшая
/// модель придумывает шаги не о том, а из общей реплики переписывает образец в ответ.
pub fn draft_dialog(message: &str, context: &str, en: bool) -> Vec<(String, String)> {
    let (system, before, samples) = if en {
        (
            "You write rules an assistant later follows when it answers. The rules say what the text of the answer must be: \
             length, language, order of parts, tone. Take the wishes from the request and add nothing else.",
            "What came before the request:",
            [
                (
                    "A skill for film reviews: five sentences, no spoilers, a score at the end",
                    "NAME: Film review\nWHEN: the user asks for a film review\nINSTRUCTIONS:\n1. Write exactly five sentences.\n\
                     2. Do not reveal the plot or the ending.\n3. End with a score from 1 to 10.",
                ),
                (
                    "Make a skill to solve maths problems for a school student",
                    "NAME: Maths for school\nWHEN: the user asks to solve a maths problem\nINSTRUCTIONS:\n\
                     1. Show the solution step by step.\n2. Explain each step in simple words.\n3. Put the final answer on the last line.",
                ),
            ],
        )
    } else {
        (
            "Ты составляешь правила, по которым ассистент потом пишет ответы. Правила говорят, каким должен быть текст ответа: \
             длина, язык, порядок частей, тон. Бери пожелания из просьбы и не добавляй лишнего.",
            "Что было до просьбы:",
            [
                (
                    "Скил для отзывов о фильмах: пять предложений, без спойлеров, в конце оценка",
                    "НАЗВАНИЕ: Отзыв о фильме\nКОГДА: просят написать отзыв о фильме\nИНСТРУКЦИИ:\n1. Напиши ровно пять предложений.\n\
                     2. Не раскрывай сюжет и развязку.\n3. В конце поставь оценку от 1 до 10.",
                ),
                (
                    "Сделай скил, чтобы решать задачи по математике для школьника",
                    "НАЗВАНИЕ: Математика для школьника\nКОГДА: просят решить задачу по математике\nИНСТРУКЦИИ:\n\
                     1. Покажи решение по шагам.\n2. Объясни каждый шаг простыми словами.\n3. Последней строкой напиши ответ.",
                ),
            ],
        )
    };
    let mut dialog = vec![("system".to_string(), system.to_string())];
    for (ask, reply) in samples {
        dialog.push(("user".into(), ask.into()));
        dialog.push(("assistant".into(), reply.into()));
    }
    let context = context.trim();
    dialog.push(("user".into(), match context.is_empty() {
        true => message.trim().to_string(),
        false => format!("{before}\n{}\n\n{}", cut(context, 3000), message.trim()),
    }));
    dialog
}

/// Та же форма для llama.cpp: небольшая модель не может от неё отступить.
pub fn draft_grammar(en: bool) -> String {
    let [name, when, steps] = if en { ["NAME", "WHEN", "INSTRUCTIONS"] } else { ["НАЗВАНИЕ", "КОГДА", "ИНСТРУКЦИИ"] };
    format!(
        r#"root ::= "{name}: " name "\n{when}: " line "\n{steps}:\n1. " line "\n2. " line "\n3. " line ("\n4. " line)?
name ::= [^\n:*]{{4,50}}
line ::= [^\n]{{12,160}}"#
    )
}

/// Описание с темой из самой просьбы: по этим словам `pick` потом находит скил, как бы модель его ни назвала.
pub fn with_topic(when: &str, message: &str) -> String {
    static TOPIC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:скилл?|skill),?\s+([^:.,;!?\n]{4,100})").expect("регулярное выражение"));
    static REMEMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\W*(?:запомни(?:те)?|на будущее|впредь|отныне|remember|from now on|in (?:the )?future|[\s,:—-])+")
            .expect("регулярное выражение")
    });
    let topic = match TOPIC.captures(message).and_then(|c| c.get(1)) {
        Some(m) => m.as_str().trim().to_string(),
        None if worth_keeping(message) => cut(REMEMBER.replace(message, "").trim(), 100),
        None => String::new(),
    };
    match topic.is_empty() || when.to_lowercase().contains(&topic.to_lowercase()) {
        true => when.trim().to_string(),
        false => format!("{} ({topic})", when.trim().trim_end_matches('.')),
    }
}

/// Небольшие модели теряют часть пожеланий, поэтому просьба хранится в скиле дословно.
pub fn with_wishes(body: &str, message: &str, en: bool) -> String {
    let title = if en { "The user's own words, they matter most:" } else { "Слова пользователя, они важнее всего:" };
    format!("{title} {}\n\n{}", cut(&message.split_whitespace().collect::<Vec<_>>().join(" "), 600), body.trim())
}

/// Разбирает форму из `draft_dialog`: название, когда применять, инструкции.
pub fn read_draft(text: &str) -> Option<(String, String, String)> {
    let (mut name, mut when, mut body) = (String::new(), String::new(), Vec::new());
    let mut in_body = false;
    for line in text.lines().filter(|l| !l.trim_start().starts_with("```")) {
        let plain = line.trim().trim_matches(['*', '#', ' ']);
        let (key, value) = plain.split_once(':').unwrap_or((plain, ""));
        let value = value.trim().trim_matches(['*', '"', ' ']).to_string();
        match key.trim().trim_matches('*').to_uppercase().as_str() {
            "НАЗВАНИЕ" | "NAME" if name.is_empty() && !in_body => name = value,
            "КОГДА" | "ОПИСАНИЕ" | "WHEN" | "DESCRIPTION" if when.is_empty() && !in_body => when = value,
            "ИНСТРУКЦИИ" | "INSTRUCTIONS" if !in_body => {
                in_body = true;
                body.push(value);
            }
            _ if in_body => body.push(line.trim_end().to_string()),
            _ => {}
        }
    }
    let body = body.join("\n").trim().to_string();
    (!name.is_empty() && !body.is_empty()).then_some((name, when, body))
}

/// Что увидит пользователь после записи скила.
pub fn saved_note(s: &Skill, en: bool) -> String {
    let (title, when) = if en {
        (format!("Saved the skill \"{}\". You can edit or delete it in Skills.", s.name), "When to use:")
    } else {
        (format!("Скил «{}» сохранён. Изменить или удалить его можно в разделе «Скилы».", s.name), "Когда применять:")
    };
    let when = if s.description.is_empty() { String::new() } else { format!("\n\n{when} {}", s.description) };
    format!("{title}{when}\n\n{}", s.instructions)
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
    fn model_writes_only_its_own_skills() {
        let t = Tmp::new();
        let root = t.0.join("skills");
        let mine = save(&root, None, "Отчёт", "Когда просят отчёт", "Пиши три пункта").unwrap();
        let a = save_by_model(&root, "«Отчёт»", "d", "1. Собери факты по порядку").unwrap();
        assert!(a.by_model && a.id != mine.id && !mine.by_model);
        let b = save_by_model(&root, "отчёт", "d", "1. Собери факты и сделай вывод").unwrap();
        assert_eq!((b.id.as_str(), list(&root).len()), (a.id.as_str(), 2));
        assert_eq!(load(&root, &mine.id).unwrap().instructions, "Пиши три пункта");
        // Человек поправил скил: теперь модель его не переписывает.
        assert!(!save(&root, Some(&a.id), "Отчёт", "d", "Мой текст инструкций").unwrap().by_model);
        assert_ne!(save_by_model(&root, "Отчёт", "d", "1. Совсем другой текст").unwrap().id, a.id);
        assert!(save_by_model(&root, "x", "", "коротко").is_err());
    }

    #[test]
    fn fitting_skill_is_picked() {
        let t = Tmp::new();
        let root = t.0.join("skills");
        save(&root, None, "Недельный отчёт", "Когда просят отчёт за неделю", "x").unwrap();
        save(&root, None, "Проверка кода", "Когда просят проверить код или найти в нём ошибку", "x").unwrap();
        save(&root, None, "commit-message", "When the user asks for a commit message", "x").unwrap();
        let all = list(&root);
        let names = |m: &str| pick(&all, m).into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names("Сделай недельный отчет: починил вход"), ["Недельный отчёт"]);
        assert_eq!(names("Write a commit message: fixed login"), ["commit-message"]);
        assert_eq!(names("Найди ошибку и проверь функцию"), ["Проверка кода"]);
        for m in ["Привет, как дела?", "Когда нужно поливать кактус?", "Write a poem for the user", ""] {
            assert!(names(m).is_empty(), "{m}");
        }
        let near = |m: &str| all.iter().filter(|s| is_near(s, m)).count();
        assert_eq!((near("Узнай погоду в Москве"), near("Нужен отчёт за май")), (0, 1));
        assert_eq!(find(&all, "недельный-отчёт").unwrap().name, "Недельный отчёт");
        assert_eq!(find(&all, "Commit message").unwrap().name, "commit-message");
        assert!(find(&all, "другое").is_none());

        let when = with_topic("создание коммитов в git.", "Создай скил для сообщений коммитов: коротко, на английском");
        assert_eq!(when, "создание коммитов в git (для сообщений коммитов)");
        save_by_model(&root, "Скрипт", &when, "1. Пиши коротко и ясно.").unwrap();
        assert!(pick(&list(&root), "Напиши сообщение для коммита: исправил вход").iter().any(|s| s.name == "Скрипт"));
        assert_eq!(with_topic("когда просят", "Сохрани это как скил"), "когда просят");
    }

    #[test]
    fn request_for_a_new_skill_is_recognised() {
        for m in ["Создай скил для проверки кода", "напиши мне скилл: письма клиентам", "Сохрани это как скил",
            "Create a skill for release notes", "Please save this as a skill."] {
            assert!(wants_new(m), "{m}");
            assert_eq!(refers_back(m), m.contains("это") || m.contains("this"), "{m}");
        }
        for m in ["Напиши отчёт, используя скил «Отчёт»", "Какие скилы есть?", "Write a report using the skill",
            "Напиши про скиллы в играх", "Сделай отчёт. Скил уже включён", "make a skillet recipe"] {
            assert!(!wants_new(m), "{m}");
        }
    }

    #[test]
    fn draft_form_is_read() {
        let text = "**НАЗВАНИЕ:** Проверка кода\nКОГДА: просят проверить код\n\n**ИНСТРУКЦИИ:**\n1. Прочитай код: весь.\n2. Найди ошибки.";
        let (n, w, b) = read_draft(text).unwrap();
        assert_eq!((n.as_str(), w.as_str()), ("Проверка кода", "просят проверить код"));
        assert_eq!(b, "1. Прочитай код: весь.\n2. Найди ошибки.");
        assert!(read_draft("NAME: A\nWHEN: b\nINSTRUCTIONS:\n1. go").is_some());
        assert!(read_draft("Просто текст").is_none());
        for (en, key) in [(false, "НАЗВАНИЕ"), (true, "NAME")] {
            assert!(draft_grammar(en).starts_with(&format!("root ::= \"{key}: \" name \"\\n")));
            let dialog = draft_dialog("Просьба", "Разговор", en);
            assert_eq!((dialog.len(), dialog[5].1.contains("Разговор\n\nПросьба")), (6, true));
            assert!(dialog[2].1.contains(key) && read_draft(&dialog[4].1).is_some());
        }
        assert!(with_wishes("1. Шаг", "Создай скил:\nкоротко", false).contains("Создай скил: коротко\n\n1. Шаг"));
    }

    #[test]
    fn lasting_wish_is_recognised() {
        for m in ["Запомни на будущее: письма пиши коротко", "Всегда отвечай списком", "From now on answer in French"] {
            assert!(worth_keeping(m), "{m}");
        }
        assert!(is_lasting_rule("Запомни на будущее: письма клиентам пиши коротко") && !is_lasting_rule("Запомни, меня зовут Аня"));
        assert_eq!(with_topic("просят письмо", "Запомни на будущее: письма клиентам пиши коротко"), "просят письмо (письма клиентам пиши коротко)");
        assert!(in_english("Create a skill", false) && !in_english("Скил для git", true) && in_english("2+2", true));
        for m in ["Напиши сообщение для коммита", "What is 2+2?", "Почему кошки всегда спят?"] {
            assert!(!worth_keeping(m), "{m}");
        }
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
            by_model: false,
        };
        let text = prompt(&[skill(1), skill(2), skill(3)], false).join("\n");
        assert!(text.chars().count() < MAX_PROMPT_TOTAL + 200 && text.contains("## S3"));
        assert!(prompt(&[], true).is_empty());
    }
}
