use chrono::{DateTime, Duration, Utc};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

const EMBEDDING_DIMS: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String,
    pub chat_id: String,
    pub model_id: String,
    pub memory_type: String,
    pub content: String,
    pub importance: f32,
    pub tags: Vec<String>,
    /// Вычисляется из текста при загрузке, на диск не пишется.
    #[serde(skip)]
    pub embedding: Vec<f32>,
    pub created_at: DateTime<Utc>,
    pub last_accessed: DateTime<Utc>,
    pub access_count: u32,
    pub transferable: bool,
    pub source_agent_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTransferResult {
    pub moved: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StmEntry {
    pub role: String,
    pub content: String,
    pub tokens: u32,
    pub timestamp: DateTime<Utc>,
}

/// Какие записи долгой памяти доступны чату.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryScope {
    Chat,
    Model,
    Global,
}

impl MemoryScope {
    pub fn parse(s: &str) -> Self {
        match s {
            "GLOBAL" => Self::Global,
            "MODEL_SHARED" => Self::Model,
            _ => Self::Chat,
        }
    }

    fn allows(self, e: &MemoryEntry, chat_id: &str, model_id: &str) -> bool {
        e.chat_id == chat_id
            || (e.transferable
                && match self {
                    Self::Chat => false,
                    Self::Model => e.model_id == model_id,
                    Self::Global => true,
                })
    }
}

pub struct MemoryStore {
    ltm: RwLock<HashMap<String, MemoryEntry>>,
    stm: RwLock<HashMap<String, Vec<StmEntry>>>,
    encrypt: RwLock<bool>,
    max_entries: RwLock<usize>,
    /// `None` — память только в процессе (тесты).
    file: Option<PathBuf>,
    save_lock: Mutex<()>,
}

impl MemoryStore {
    pub fn new() -> Self {
        let dir = crate::app_paths::app_data_dir().join("memory");
        fs::create_dir_all(&dir).ok();
        Self::open(Some(dir.join("ltm.json")))
    }

    fn open(file: Option<PathBuf>) -> Self {
        let store = Self {
            ltm: RwLock::default(),
            stm: RwLock::default(),
            encrypt: RwLock::new(false),
            max_entries: RwLock::new(10_000),
            file,
            save_lock: Mutex::new(()),
        };
        store.load();
        store
    }

    /// Применяет настройки; при смене режима шифрования сразу перезаписывает файл.
    pub fn configure(&self, encrypt: bool, max_entries: u32) -> Result<(), String> {
        *self.max_entries.write() = max_entries.max(1) as usize;
        let changed = std::mem::replace(&mut *self.encrypt.write(), encrypt) != encrypt;
        if changed && !self.ltm.read().is_empty() {
            self.persist()?;
        }
        Ok(())
    }

    fn load(&self) {
        let Some(path) = self.file.as_ref().filter(|p| p.exists()) else {
            return;
        };
        let loaded = fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|raw| {
                let encrypted = !raw.trim_start().starts_with('{');
                let json = crate::storage_crypto::decode_from_disk(&raw)?;
                let map = serde_json::from_str::<HashMap<String, MemoryEntry>>(&json)
                    .map_err(|e| e.to_string())?;
                Ok((map, encrypted))
            });
        match loaded {
            Ok((mut map, encrypted)) => {
                for e in map.values_mut() {
                    e.embedding = embed(&e.content);
                }
                *self.ltm.write() = map;
                *self.encrypt.write() = encrypted;
            }
            Err(e) => {
                tracing::error!("память не прочитана, файл сохранён рядом: {e}");
                crate::app_paths::preserve_unreadable(path);
            }
        }
    }

    pub fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        let _guard = self.save_lock.lock();
        let json = serde_json::to_string(&*self.ltm.read()).map_err(|e| e.to_string())?;
        let data = crate::storage_crypto::encode_for_disk(&json, *self.encrypt.read())?;
        crate::app_paths::write_atomic(path, data.as_bytes())
    }

    fn persist_logged(&self) {
        if let Err(e) = self.persist() {
            tracing::error!("память не сохранена: {e}");
        }
    }

    pub fn touch_ltm(&self, ids: &[String]) {
        let mut ltm = self.ltm.write();
        for id in ids {
            if let Some(entry) = ltm.get_mut(id) {
                entry.last_accessed = Utc::now();
                entry.access_count = entry.access_count.saturating_add(1);
            }
        }
    }

    pub fn add_stm(&self, chat_id: &str, role: &str, content: &str, max_tokens: u32) {
        let mut stm = self.stm.write();
        let entries = stm.entry(chat_id.to_string()).or_default();
        entries.push(StmEntry {
            role: role.to_string(),
            content: content.to_string(),
            tokens: estimate_tokens(content),
            timestamp: Utc::now(),
        });
        let mut total: u32 = entries.iter().map(|e| e.tokens).sum();
        // Последнюю реплику оставляем, даже если она одна больше лимита.
        while total > max_tokens && entries.len() > 1 {
            total -= entries.remove(0).tokens;
        }
    }

    /// Восстанавливает диалог после перезапуска, если в памяти процесса его ещё нет.
    pub fn seed_stm(&self, chat_id: &str, history: &[(String, String)], max_tokens: u32) {
        if self.stm.read().get(chat_id).is_some_and(|e| !e.is_empty()) {
            return;
        }
        for (role, content) in history {
            if !content.trim().is_empty() {
                self.add_stm(chat_id, role, content, max_tokens);
            }
        }
    }

    pub fn get_stm(&self, chat_id: &str) -> Vec<StmEntry> {
        self.stm.read().get(chat_id).cloned().unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_ltm(
        &self,
        chat_id: &str,
        model_id: &str,
        content: &str,
        importance: f32,
        tags: Vec<String>,
        transferable: bool,
        agent_id: Option<String>,
    ) -> MemoryEntry {
        let now = Utc::now();
        let entry = {
            let mut ltm = self.ltm.write();
            // Повтор того же текста в том же чате усиливает запись, а не плодит копии.
            if let Some(e) = ltm
                .values_mut()
                .find(|e| e.chat_id == chat_id && e.content == content)
            {
                e.importance = e.importance.max(importance);
                e.last_accessed = now;
                e.access_count = e.access_count.saturating_add(1);
                e.clone()
            } else {
                let entry = MemoryEntry {
                    id: Uuid::new_v4().to_string(),
                    chat_id: chat_id.to_string(),
                    model_id: model_id.to_string(),
                    memory_type: "long_term".into(),
                    content: content.to_string(),
                    importance,
                    tags,
                    embedding: embed(content),
                    created_at: now,
                    last_accessed: now,
                    access_count: 0,
                    transferable,
                    source_agent_id: agent_id,
                };
                ltm.insert(entry.id.clone(), entry.clone());
                let max = *self.max_entries.read();
                while ltm.len() > max {
                    let weakest = ltm
                        .values()
                        .filter(|e| e.id != entry.id)
                        .min_by(|a, b| {
                            a.importance
                                .total_cmp(&b.importance)
                                .then(a.last_accessed.cmp(&b.last_accessed))
                        })
                        .map(|e| e.id.clone());
                    match weakest {
                        Some(id) => ltm.remove(&id),
                        None => break,
                    };
                }
                entry
            }
        };
        self.persist_logged();
        entry
    }

    /// Доступные чату записи по убыванию сходства с запросом. Несвязанные не возвращаются.
    pub fn recall_ltm(
        &self,
        chat_id: &str,
        model_id: &str,
        scope: MemoryScope,
        query: &str,
        top_k: usize,
    ) -> Vec<(f32, MemoryEntry)> {
        let q = embed(query);
        let mut hits: Vec<(f32, MemoryEntry)> = self
            .ltm
            .read()
            .values()
            .filter(|e| scope.allows(e, chat_id, model_id))
            .map(|e| (dot(&q, &e.embedding), e))
            .filter(|(sim, _)| *sim > 0.12)
            .map(|(sim, e)| (sim, e.clone()))
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.truncate(top_k);
        hits
    }

    pub fn transfer_memory(
        &self,
        entry_ids: &[String],
        to_chat: &str,
        to_model: Option<&str>,
    ) -> Result<MemoryTransferResult, String> {
        let mut moved = 0;
        {
            let mut ltm = self.ltm.write();
            for id in entry_ids {
                if let Some(entry) = ltm.get_mut(id).filter(|e| e.transferable) {
                    entry.chat_id = to_chat.to_string();
                    if let Some(m) = to_model {
                        entry.model_id = m.to_string();
                    }
                    entry.last_accessed = Utc::now();
                    moved += 1;
                }
            }
        }
        self.persist()?;
        Ok(MemoryTransferResult { moved })
    }

    pub fn get_all_ltm(&self, chat_id: Option<&str>) -> Vec<MemoryEntry> {
        let mut out: Vec<_> = self
            .ltm
            .read()
            .values()
            .filter(|e| chat_id.is_none_or(|c| c == e.chat_id))
            .cloned()
            .collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        out
    }

    /// Сводит короткую память в долгую. Из длинного диалога уходят старые реплики,
    /// последние остаются, чтобы модель не потеряла нить разговора.
    pub fn consolidate_stm_to_ltm(&self, chat_id: &str, model_id: &str) -> Option<MemoryEntry> {
        const KEEP: usize = 6;
        let entries: Vec<StmEntry> = {
            let mut stm = self.stm.write();
            let all = stm.get_mut(chat_id)?;
            if all.len() > KEEP {
                all.drain(..all.len() - KEEP).collect()
            } else {
                all.clone()
            }
        };
        if entries.is_empty() {
            return None;
        }
        let summary = entries
            .iter()
            .map(|e| format!("[{}] {}", e.role, e.content))
            .collect::<Vec<_>>()
            .join("\n");
        Some(self.add_ltm(
            chat_id,
            model_id,
            &summary,
            0.8,
            vec!["consolidated".into()],
            true,
            None,
        ))
    }

    /// Забывает короткую память с указанием возраста в минутах (0 — не забывать).
    pub fn expire_stm(&self, chat_id: &str, ttl_minutes: u32) {
        if ttl_minutes == 0 {
            return;
        }
        let cutoff = Utc::now() - Duration::minutes(ttl_minutes as i64);
        if let Some(e) = self.stm.write().get_mut(chat_id) {
            e.retain(|x| x.timestamp >= cutoff);
        }
    }

    /// Удаляет всё, что запомнено о чате.
    pub fn forget_chat(&self, chat_id: &str) -> Result<(), String> {
        self.stm.write().remove(chat_id);
        self.ltm.write().retain(|_, e| e.chat_id != chat_id);
        self.persist()
    }
}

/// Грубая оценка числа токенов без модели, с запасом: кириллица дробится мельче латиницы.
pub fn estimate_tokens(text: &str) -> u32 {
    let (ascii, other) = text.chars().fold((0u32, 0u32), |(a, o), c| {
        if c.is_ascii() { (a + 1, o) } else { (a, o + 1) }
    });
    ascii.div_ceil(3) + (other * 2).div_ceil(3)
}

/// Лексический вектор: хэши слов и триграмм. Триграммы сближают формы одного слова.
fn embed(text: &str) -> Vec<f32> {
    let mut v = vec![0f32; EMBEDDING_DIMS];
    let mut add = |feature: &str, weight: f32| {
        let mut h: u32 = 0x811c_9dc5;
        for b in feature.bytes() {
            h = (h ^ b as u32).wrapping_mul(0x0100_0193);
        }
        v[(h ^ (h >> 15)) as usize % EMBEDDING_DIMS] += weight;
    };
    let lower = text.to_lowercase();
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() < 3 && !word.chars().any(|c| c.is_numeric()) {
            continue;
        }
        add(word, 1.0);
        for t in chars.windows(3) {
            add(&t.iter().collect::<String>(), 0.4);
        }
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn similarity(a: &MemoryEntry, b: &MemoryEntry) -> f32 {
    dot(&a.embedding, &b.embedding)
}

#[cfg(test)]
impl MemoryStore {
    pub fn in_memory() -> Self {
        Self::open(None)
    }

    pub fn age_all(&self, by: Duration) {
        for e in self.ltm.write().values_mut() {
            e.created_at -= by;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> MemoryStore {
        MemoryStore::open(None)
    }

    fn add(s: &MemoryStore, chat: &str, model: &str, text: &str) -> String {
        s.add_ltm(chat, model, text, 0.5, vec![], true, None).id
    }

    #[test]
    fn transfer_moves_entries_without_deadlock() {
        let s = store();
        let id = add(&s, "a", "m", "факт");
        assert_eq!(s.transfer_memory(&[id], "b", None).unwrap().moved, 1);
        assert!(s.get_all_ltm(Some("a")).is_empty());
        assert_eq!(s.get_all_ltm(Some("b")).len(), 1);
    }

    #[test]
    fn recall_finds_related_text_and_respects_scope() {
        let s = store();
        add(&s, "a", "m1", "Мою собаку зовут Рекс");
        add(&s, "a", "m1", "Рецепт борща со свёклой");
        add(&s, "b", "m1", "Кличка собаки соседа — Бим");
        let one = s.recall_ltm("a", "m1", MemoryScope::Chat, "как зовут собаку?", 5);
        assert!(one[0].1.content.contains("Рекс"));
        assert!(one.iter().all(|(_, e)| e.chat_id == "a"));
        let all = s.recall_ltm("a", "m2", MemoryScope::Global, "собаки", 5);
        assert!(all.iter().any(|(_, e)| e.chat_id == "b"));
        let model = s.recall_ltm("a", "m2", MemoryScope::Model, "собаки", 5);
        assert!(model.iter().all(|(_, e)| e.chat_id == "a"));
    }

    #[test]
    fn limits_and_duplicates() {
        let s = store();
        s.configure(false, 2).unwrap();
        add(&s, "a", "m", "один");
        add(&s, "a", "m", "один");
        assert_eq!(s.get_all_ltm(None).len(), 1);
        add(&s, "a", "m", "два");
        add(&s, "a", "m", "три");
        let left = s.get_all_ltm(None);
        assert_eq!(left.len(), 2);
        assert!(left.iter().any(|e| e.content == "три"));
    }

    #[test]
    fn stm_keeps_last_turn_and_seeds_once() {
        let s = store();
        s.seed_stm("c", &[("user".into(), "привет".into())], 100);
        s.seed_stm("c", &[("user".into(), "ещё раз".into())], 100);
        assert_eq!(s.get_stm("c").len(), 1);
        s.add_stm("c", "user", &"слово ".repeat(500), 100);
        assert_eq!(s.get_stm("c").len(), 1);
    }

    #[test]
    fn file_roundtrip_and_unreadable_file_is_preserved() {
        let dir = std::env::temp_dir().join(format!("silenium-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ltm.json");
        add(&MemoryStore::open(Some(file.clone())), "a", "m", "Рекс");
        let again = MemoryStore::open(Some(file.clone()));
        assert_eq!(again.recall_ltm("a", "m", MemoryScope::Chat, "Рекс", 1).len(), 1);

        fs::write(&file, "SLN1:испорчено").unwrap();
        let broken = MemoryStore::open(Some(file.clone()));
        add(&broken, "a", "m", "новое");
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n.contains("unreadable")), "{names:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
