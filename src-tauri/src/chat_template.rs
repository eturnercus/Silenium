//! Build model-specific chat prompts for llama-cli.
//! Формат берётся из самого GGUF (`tokenizer.chat_template`), а имя файла — запасной признак.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::LazyLock;

type Message = (String, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    ChatMl,
    Llama3,
    Mistral,
    Gemma,
    Phi,
    Zephyr,
    Granite,
}

pub fn format_messages_prompt(model_path: &str, messages: &[Message]) -> Result<String, String> {
    if messages.iter().all(|(_, c)| c.trim().is_empty()) {
        return Err("Пустой запрос".into());
    }
    Ok(format_for(detect_family(model_path), messages))
}

fn detect_family(model_path: &str) -> Family {
    static CACHE: LazyLock<Mutex<HashMap<String, Family>>> = LazyLock::new(Mutex::default);
    if let Some(f) = CACHE.lock().get(model_path) {
        return *f;
    }
    let family = read_gguf_template(Path::new(model_path))
        .and_then(|t| family_from_template(&t))
        .unwrap_or_else(|| family_from_name(model_path));
    CACHE.lock().insert(model_path.to_string(), family);
    family
}

fn family_from_template(t: &str) -> Option<Family> {
    [
        ("<|im_start|>", Family::ChatMl),
        ("<|start_of_role|>", Family::Granite),
        ("<|start_header_id|>", Family::Llama3),
        ("<start_of_turn>", Family::Gemma),
        ("<|end|>", Family::Phi),
        ("<|user|>", Family::Zephyr),
        ("[INST]", Family::Mistral),
    ]
    .into_iter()
    .find(|(marker, _)| t.contains(marker))
    .map(|(_, f)| f)
}

fn family_from_name(model_path: &str) -> Family {
    let name = model_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(model_path)
        .to_lowercase();
    if name.contains("tinyllama") || name.contains("zephyr") {
        Family::Zephyr
    } else if name.contains("smollm") || name.contains("qwen") {
        Family::ChatMl
    } else if name.contains("granite") {
        Family::Granite
    } else if name.contains("llama") {
        Family::Llama3
    } else if name.contains("mistral") || name.contains("mixtral") {
        Family::Mistral
    } else if name.contains("gemma") {
        Family::Gemma
    } else if name.contains("phi") {
        Family::Phi
    } else {
        Family::ChatMl
    }
}

/// Читает строку `tokenizer.chat_template` из заголовка GGUF v2/v3.
fn read_gguf_template(path: &Path) -> Option<String> {
    let mut r = BufReader::with_capacity(1 << 20, File::open(path).ok()?);
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic).ok()?;
    if &magic != b"GGUF" || !(2..=3).contains(&u32_le(&mut r)?) {
        return None;
    }
    let _tensors = u64_le(&mut r)?;
    let pairs = u64_le(&mut r)?;
    for _ in 0..pairs.min(100_000) {
        let key = gguf_string(&mut r)?;
        let kind = u32_le(&mut r)?;
        if key == b"tokenizer.chat_template" && kind == 8 {
            return String::from_utf8(gguf_string(&mut r)?).ok();
        }
        skip_value(&mut r, kind)?;
    }
    None
}

fn u32_le(r: &mut impl Read) -> Option<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

fn u64_le(r: &mut impl Read) -> Option<u64> {
    let mut b = [0; 8];
    r.read_exact(&mut b).ok()?;
    Some(u64::from_le_bytes(b))
}

fn gguf_string(r: &mut impl Read) -> Option<Vec<u8>> {
    let len = u64_le(r)?;
    if len > 4 << 20 {
        return None;
    }
    let mut b = vec![0; len as usize];
    r.read_exact(&mut b).ok()?;
    Some(b)
}

fn skip(r: &mut impl Read, n: u64) -> Option<()> {
    (std::io::copy(&mut r.take(n), &mut std::io::sink()).ok()? == n).then_some(())
}

fn skip_value(r: &mut impl Read, kind: u32) -> Option<()> {
    let size = |k: u32| -> Option<u64> { match k {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    } };
    match kind {
        8 => {
            let n = u64_le(r)?;
            skip(r, n)
        }
        9 => {
            let item = u32_le(r)?;
            let count = u64_le(r)?;
            if item == 8 {
                for _ in 0..count {
                    let n = u64_le(r)?;
                    skip(r, n)?;
                }
                Some(())
            } else {
                skip(r, size(item)?.checked_mul(count)?)
            }
        }
        k => skip(r, size(k)?),
    }
}

fn format_for(family: Family, messages: &[Message]) -> String {
    let turns: Vec<(&str, &str)> = messages
        .iter()
        .filter(|(_, c)| !c.trim().is_empty())
        .map(|(r, c)| (r.as_str(), c.trim()))
        .collect();
    let simple = |open: fn(&str) -> String, close: &str, tail: &str| {
        let body: String = turns
            .iter()
            .map(|(r, c)| format!("{}{c}{close}", open(r)))
            .collect();
        body + tail
    };
    match family {
        Family::ChatMl => simple(
            |r| format!("<|im_start|>{r}\n"),
            "<|im_end|>\n",
            "<|im_start|>assistant\n",
        ),
        // BOS добавляет сам llama.cpp.
        Family::Llama3 => simple(
            |r| format!("<|start_header_id|>{r}<|end_header_id|>\n\n"),
            "<|eot_id|>",
            "<|start_header_id|>assistant<|end_header_id|>\n\n",
        ),
        Family::Granite => simple(
            |r| format!("<|start_of_role|>{r}<|end_of_role|>"),
            "<|end_of_text|>\n",
            "<|start_of_role|>assistant<|end_of_role|>",
        ),
        Family::Phi => simple(|r| format!("<|{r}|>\n"), "<|end|>\n", "<|assistant|>\n"),
        Family::Zephyr => simple(|r| format!("<|{r}|>\n"), "</s>\n", "<|assistant|>\n"),
        // У Gemma и Mistral нет роли system: инструкции идут в первую реплику пользователя.
        Family::Gemma => {
            let mut out = String::new();
            for (role, text) in merge_system(&turns) {
                let role = if role == "assistant" { "model" } else { "user" };
                out += &format!("<start_of_turn>{role}\n{text}<end_of_turn>\n");
            }
            out + "<start_of_turn>model\n"
        }
        Family::Mistral => merge_system(&turns)
            .into_iter()
            .map(|(role, text)| {
                if role == "assistant" {
                    format!(" {text}</s>")
                } else {
                    format!("[INST] {text} [/INST]")
                }
            })
            .collect(),
    }
}

fn merge_system<'a>(turns: &[(&'a str, &'a str)]) -> Vec<(&'a str, String)> {
    let mut system = String::new();
    let mut out: Vec<(&str, String)> = Vec::new();
    for (role, text) in turns {
        match *role {
            "system" => system = format!("{system}{text}\n\n"),
            "assistant" => out.push(("assistant", text.to_string())),
            _ => out.push(("user", format!("{}{text}", std::mem::take(&mut system)))),
        }
    }
    if !system.is_empty() {
        out.push(("user", system.trim_end().to_string()));
    }
    out
}

/// Убирает самые старые реплики, пока запрос не поместится в контекст.
/// Системная инструкция и последняя реплика остаются всегда; последняя при нужде укорачивается.
pub fn trim_messages_for_context(
    mut messages: Vec<Message>,
    n_ctx: u32,
    reserve_completion: u32,
) -> Vec<Message> {
    let budget = n_ctx.saturating_sub(reserve_completion).max(256);
    let cost = |m: &[Message]| -> u32 {
        m.iter()
            .map(|(_, c)| crate::memory::estimate_tokens(c) + 8)
            .sum()
    };
    let start = usize::from(messages.first().is_some_and(|(r, _)| r == "system"));
    while cost(&messages) > budget && messages.len() > start + 1 {
        messages.remove(start);
        // Диалог должен начинаться с реплики пользователя.
        while messages.len() > start + 1 && messages[start].0 == "assistant" {
            messages.remove(start);
        }
    }
    let total = cost(&messages);
    if total > budget {
        if let Some((_, last)) = messages.last_mut() {
            let own = crate::memory::estimate_tokens(last).max(1);
            let room = own.saturating_sub(total - budget).max(64);
            let chars = last.chars().count();
            let keep = (chars as u64 * room as u64 / own as u64) as usize;
            if keep < chars {
                let head: String = last.chars().take(keep * 2 / 3).collect();
                let tail: String = last.chars().skip(chars - keep / 3).collect();
                *last = format!("{head}\n[… текст сокращён: не помещается в контекст …]\n{tail}");
            }
        }
    }
    messages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs(list: &[(&str, &str)]) -> Vec<Message> {
        list.iter().map(|(r, c)| (r.to_string(), c.to_string())).collect()
    }

    #[test]
    fn chatml_closes_every_turn() {
        let m = msgs(&[("system", "S"), ("user", "Привет")]);
        assert_eq!(
            format_messages_prompt("model-Qwen2-1.5B.gguf", &m).unwrap(),
            "<|im_start|>system\nS<|im_end|>\n<|im_start|>user\nПривет<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn granite_roles() {
        assert_eq!(
            format_messages_prompt("granite-4.0-h-1b.gguf", &msgs(&[("system", "S"), ("user", "U")])).unwrap(),
            "<|start_of_role|>system<|end_of_role|>S<|end_of_text|>\n<|start_of_role|>user<|end_of_role|>U<|end_of_text|>\n<|start_of_role|>assistant<|end_of_role|>"
        );
        assert_eq!(family_from_template("<|start_of_role|>"), Some(Family::Granite));
        // У Granite 4.2 обычный ChatML.
        assert_eq!(family_from_template("<|im_start|>system"), Some(Family::ChatMl));
    }

    #[test]
    fn gemma_and_mistral_fold_system_into_user() {
        let m = msgs(&[("system", "S"), ("user", "U"), ("assistant", "A"), ("user", "V")]);
        assert_eq!(format_for(Family::Mistral, &m), "[INST] S\n\nU [/INST] A</s>[INST] V [/INST]");
        let g = format_for(Family::Gemma, &m);
        assert!(g.starts_with("<start_of_turn>user\nS\n\nU<end_of_turn>"));
        assert!(g.contains("<start_of_turn>model\nA") && !g.contains("system"));
    }

    #[test]
    fn reads_template_from_gguf_header() {
        let s = |b: &mut Vec<u8>, t: &str| {
            b.extend((t.len() as u64).to_le_bytes());
            b.extend(t.as_bytes());
        };
        let mut b = b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend(2u64.to_le_bytes());
        s(&mut b, "tokenizer.tokens");
        b.extend(9u32.to_le_bytes());
        b.extend(8u32.to_le_bytes());
        b.extend(2u64.to_le_bytes());
        s(&mut b, "a");
        s(&mut b, "bc");
        s(&mut b, "tokenizer.chat_template");
        b.extend(8u32.to_le_bytes());
        s(&mut b, "{{ '<start_of_turn>' }}");
        let path = std::env::temp_dir().join(format!("silenium-{}.gguf", uuid::Uuid::new_v4()));
        std::fs::write(&path, b).unwrap();
        let family = detect_family(path.to_str().unwrap());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(family, Family::Gemma);
    }

    #[test]
    fn trim_keeps_system_and_latest_turn() {
        let mut m = msgs(&[("system", "S")]);
        for i in 0..40 {
            m.push(("user".into(), format!("msg {i} {}", "слово ".repeat(60))));
            m.push(("assistant".into(), format!("reply {i}")));
        }
        m.push(("user".into(), "последний".into()));
        let t = trim_messages_for_context(m, 2048, 512);
        assert!(t.len() < 40);
        assert_eq!((t[0].0.as_str(), t[1].0.as_str()), ("system", "user"));
        assert_eq!(t.last().unwrap().1, "последний");
    }

    #[test]
    fn trim_shortens_a_single_huge_message() {
        let t = trim_messages_for_context(msgs(&[("user", &"текст ".repeat(20_000))]), 2048, 512);
        assert!(crate::memory::estimate_tokens(&t[0].1) <= 1600);
    }
}
