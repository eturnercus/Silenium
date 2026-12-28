//! Strip ChatML / template leaks and runaway multi-turn generations from model text.

const IM_END: &str = concat!("<|", "im_end", "|>");

const TEMPLATE_MARKERS: &[&str] = &[
    "<|im_start|>",
    IM_END,
    "<|im_end|>",
    "<|redacted_im_start|>",
    "<|eot_id|>",
    "<|endoftext|>",
    "<|begin_of_text|>",
    "<|im",
    "<|redacted",
    "<|end_of_text|>",
    "<|start_of_role|>",
    "<|end_of_role|>",
    "<|start_header_id|>",
    "<|end_header_id|>",
    "<|end|>",
    "<|user|>",
    "<|assistant|>",
    "<|system|>",
    "<start_of_turn>",
    "<end_of_turn>",
    "[INST]",
    "[/INST]",
    "<<SYS>>",
    "<</SYS>>",
];

const ROLE_LEAK_MARKERS: &[&str] = &[
    "\nuser:",
    "\nassistant:",
    "\nUser:",
    "\nAssistant:",
];

/// Bracketed innovation/injection tags that small models often echo from the system prompt.
const INNOVATION_LEAK_MARKERS: &[&str] = &[
    "[context DNA",
    "[context DNA]",
    "[temporal anchor]",
    "[thought stream",
    "[holographic context]",
    "[quantum layers]",
    "[attention cascade]",
    "[emotion mirror",
    "[persona blend",
    "[meta-cognition]",
    "[whisper mode]",
    "[neural mesh]",
    "[ambient harvest]",
    "[resonance ",
    "context DNA]",
    "temporal anchor]",
];

/// True when text is a known innovation-prompt echo (old builds injected bracket tags).
pub fn is_innovation_artifact(text: &str) -> bool {
    INNOVATION_LEAK_MARKERS.iter().any(|m| text.contains(m)) || detect_repetition_loop(text)
}

pub fn truncate_at_template_leak(text: &str) -> String {
    let mut cut = text.len();
    for marker in TEMPLATE_MARKERS
        .iter()
        .chain(ROLE_LEAK_MARKERS.iter())
        .chain(INNOVATION_LEAK_MARKERS.iter())
    {
        if marker.is_empty() {
            continue;
        }
        if let Some(i) = text.find(marker) {
            cut = cut.min(i);
        }
    }
    text[..cut].trim().to_string()
}

/// Detect runaway loops: the text ends with the same meaningful phrase four times in a row.
/// Separators, tables and similar code lines are not loops.
pub fn detect_repetition_loop(text: &str) -> bool {
    const REPEATS: usize = 4;
    let mut tail: Vec<char> = text.trim_end().chars().rev().take(400).collect();
    tail.reverse();
    (8..=tail.len() / REPEATS).any(|len| {
        let unit = &tail[tail.len() - len..];
        let mut letters: Vec<char> = unit.iter().copied().filter(|c| c.is_alphabetic()).collect();
        letters.sort_unstable();
        letters.dedup();
        letters.len() >= 4
            && (2..=REPEATS).all(|n| &tail[tail.len() - len * n..tail.len() - len * (n - 1)] == unit)
    })
}

pub fn generation_should_stop(text: &str) -> bool {
    TEMPLATE_MARKERS
        .iter()
        .filter(|m| !m.is_empty())
        .any(|m| text.contains(m))
        || ROLE_LEAK_MARKERS.iter().any(|m| text.contains(m))
        || INNOVATION_LEAK_MARKERS.iter().any(|m| text.contains(m))
        || detect_repetition_loop(text)
}

/// Trailing partial ChatML token the model started but did not finish.
pub fn strip_trailing_template_fragment(text: &str) -> String {
    let mut s = text.to_string();
    const FRAGS: &[&str] = &[
        "<|im_start|>",
        "<|im_end|>",
        "<|redacted_im_start|>",
        "<|eot_id|>",
        "<|endoftext|>",
        "<|im",
        "<|",
        "<",
    ];
    loop {
        let before = s.len();
        for frag in FRAGS {
            if s.ends_with(frag) {
                s.truncate(s.len().saturating_sub(frag.len()));
            }
        }
        if s.len() == before {
            break;
        }
    }
    s.trim_end().to_string()
}

pub fn sanitize_llm_output(text: &str) -> String {
    let mut out = truncate_at_template_leak(text);
    for marker in TEMPLATE_MARKERS {
        if !marker.is_empty() {
            out = out.replace(marker, "");
        }
    }
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    strip_trailing_template_fragment(&out)
}

/// Sanitize a streaming buffer and return only the new safe suffix for the UI.
/// The second value is what the UI has now; it never moves back.
pub fn stream_delta_since(prev_sanitized: &str, accumulated_raw: &str) -> (String, String) {
    let sanitized = sanitize_llm_output(accumulated_raw);
    match sanitized.strip_prefix(prev_sanitized) {
        Some(delta) => (delta.to_string(), sanitized),
        None => (String::new(), prev_sanitized.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_trailing_partial_chatml() {
        let raw = "Назовите то, что вы хотите.<|";
        let s = sanitize_llm_output(raw);
        assert_eq!(s, "Назовите то, что вы хотите.");
    }

    #[test]
    fn strips_reported_nelzya_leak() {
        let raw = "Нельзя.<|";
        assert_eq!(sanitize_llm_output(raw), "Нельзя.");
    }

    #[test]
    fn strips_im_start_leak() {
        let raw = "Яблоко весит около 200 г.\n<|im_start|>user\nУ вас есть яблоко.";
        let s = sanitize_llm_output(raw);
        assert!(!s.contains("im_start"));
        assert!(s.starts_with("Яблоко"));
    }

    #[test]
    fn strips_redacted_template_leak() {
        let raw = "Ответ: одно яблоко.\n<|im_end|>\n<|im_start|>Ответ:\nЯблоко — единица массы.";
        let s = sanitize_llm_output(raw);
        assert!(!s.contains("redacted"));
        assert!(!s.contains("im_start"));
        assert!(s.contains("яблоко"));
    }

    #[test]
    fn strips_im_end_token() {
        let raw = format!("Нормальный ответ.{IM_END}user\nПродолжение");
        let s = sanitize_llm_output(&raw);
        assert_eq!(s, "Нормальный ответ.");
    }

    #[test]
    fn ordinary_text_is_not_cut() {
        for text in [
            "Дано: x = 2.\nРешение: 2 + 3.\nОтвет: 5",
            "let f = g <| x",
            "<s>старая цена</s> новая цена",
            "```yaml\nsystem: linux\n```",
        ] {
            assert_eq!(sanitize_llm_output(text), text);
            assert!(!generation_should_stop(text), "{text}");
        }
    }

    #[test]
    fn detects_repetition_loop() {
        let phrase = "Вариант 1: 1 яблоко = 1000 грамм. ";
        let raw = phrase.repeat(5);
        assert!(detect_repetition_loop(&raw));
    }

    #[test]
    fn strips_innovation_context_dna_leak() {
        let raw = "Test:[context DNA] 6af507f8cd7d77cc[temporal anchor] Учитывай контекст";
        let s = sanitize_llm_output(raw);
        assert!(!s.contains("[context DNA]"));
        assert!(!s.contains("[temporal anchor]"));
        assert_eq!(s, "Test:");
    }

    #[test]
    fn stops_on_innovation_marker_during_generation() {
        let raw = "Ответ.[context DNA] 6af507f8";
        assert!(generation_should_stop(raw));
    }

    #[test]
    fn strips_reported_user_artifact_loop() {
        let raw = "Test:[context DNA] 6af507f8cd7d77cc[temporal anchor] Учитывай контекст последних 60 минут разговор.[thought stream 120ms, max 1024 reasoning tokens] Сначала кратко рассуждай";
        let s = sanitize_llm_output(raw);
        assert_eq!(s, "Test:");
        assert!(is_innovation_artifact(raw));
    }

    #[test]
    fn separators_and_similar_code_are_not_loops() {
        assert!(!detect_repetition_loop(&"-".repeat(120)));
        assert!(!detect_repetition_loop(&"| --- | --- |\n".repeat(8)));
        assert!(!detect_repetition_loop(
            "let a = parse(x);\nlet b = parse(x);\nlet c = parse(x);\nlet d = parse(x);"
        ));
    }

    #[test]
    fn answer_headings_are_kept() {
        assert_eq!(sanitize_llm_output("Разбор.\nОтвет: 42"), "Разбор.\nОтвет: 42");
    }

    #[test]
    fn stream_deltas_rebuild_final_text_without_panics() {
        let raw = "Привет, <мир>!\n\n\nКод: a < b — да. 🙂";
        let (mut shown, mut out) = (String::new(), String::new());
        for (i, c) in raw.char_indices() {
            let (d, s) = stream_delta_since(&shown, &raw[..i + c.len_utf8()]);
            out.push_str(&d);
            shown = s;
        }
        assert_eq!(out, sanitize_llm_output(raw));
    }
}
