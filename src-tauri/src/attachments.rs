//! Превращает вложения в текст, который понимает языковая модель.

use base64::{engine::general_purpose::STANDARD as B64, Engine};

use crate::devices;
use crate::inference::AttachmentRef;
use crate::settings::AppSettings;

/// Сколько символов одного файла попадает в запрос.
const MAX_CHARS: usize = 12_000;

/// Блоки с содержимым вложений. Про нечитаемые файлы сказано прямо,
/// чтобы модель не выдумывала, что в них.
pub fn describe(settings: &AppSettings, attachments: &[AttachmentRef]) -> String {
    attachments
        .iter()
        .map(|a| {
            let name = a.name.replace(['\n', '\r', '"'], " ");
            match read_text(settings, a) {
                Ok(text) => {
                    let text = crate::settings_engine::neutralize_untrusted(settings, &text);
                    let total = text.chars().count();
                    let shown: String = text.chars().take(MAX_CHARS).collect();
                    let cut = if total > MAX_CHARS {
                        format!("\n[… показано {MAX_CHARS} символов из {total} …]")
                    } else {
                        String::new()
                    };
                    format!("\n\n[Вложение «{name}», начало]\n{shown}{cut}\n[Вложение «{name}», конец]")
                }
                Err(why) => {
                    format!("\n\n[Вложение «{name}»: содержимое недоступно, {why}. Не выдумывай его.]")
                }
            }
        })
        .collect()
}

fn read_text(settings: &AppSettings, a: &AttachmentRef) -> Result<String, String> {
    let limit = settings.devices.max_attachment_mb.max(1) * 1_048_576;
    let data = a.data_base64.as_deref().ok_or("файл не передан")?;
    if data.len() as u64 * 3 / 4 > limit {
        return Err(format!("файл больше {} МБ", settings.devices.max_attachment_mb));
    }
    let bytes = B64.decode(data).map_err(|_| "файл повреждён")?;

    if a.mime_type.starts_with("image/") {
        if !settings.devices.ocr_on_images {
            return Err("распознавание текста на изображениях выключено".into());
        }
        return non_empty(devices::ocr_image(&bytes)?, "на изображении нет текста");
    }
    if a.mime_type.starts_with("audio/") {
        if !settings.devices.transcribe_audio {
            return Err("расшифровка речи выключена".into());
        }
        return non_empty(devices::transcribe(&bytes, &a.name)?, "речь не распознана");
    }
    if a.mime_type.starts_with("video/") {
        return Err("видео не поддерживается".into());
    }
    if bytes.starts_with(b"%PDF") {
        return Err("PDF не поддерживается, скопируйте текст из него в сообщение".into());
    }
    decode_text(&bytes).ok_or_else(|| "это не текстовый файл".into())
}

fn non_empty(text: String, why: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        Err(why.into())
    } else {
        Ok(text)
    }
}

/// UTF-8, UTF-16 с меткой порядка байтов или Windows-1251.
fn decode_text(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Some(encoding.decode(bytes).0.into_owned());
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some(s.to_string());
    }
    let (text, _, bad) = encoding_rs::WINDOWS_1251.decode(bytes);
    let control = text
        .chars()
        .filter(|c| c.is_control() && !c.is_whitespace())
        .count();
    (!bad && control == 0).then(|| text.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime: &str, data: &[u8]) -> AttachmentRef {
        AttachmentRef {
            name: name.into(),
            mime_type: mime.into(),
            size_bytes: data.len() as u64,
            data_base64: Some(B64.encode(data)),
        }
    }

    #[test]
    fn text_reaches_the_model() {
        let s = AppSettings::default();
        let t = describe(&s, &[file("a.py", "", "print('привет')".as_bytes())]);
        assert!(t.contains("print('привет')"));
        // «Привет» в Windows-1251
        let t = describe(&s, &[file("b.txt", "text/plain", b"\xcf\xf0\xe8\xe2\xe5\xf2")]);
        assert!(t.contains("Привет"), "{t}");
    }

    #[test]
    fn unreadable_files_are_named_as_such() {
        let s = AppSettings::default();
        for f in [file("a.pdf", "application/pdf", b"%PDF-1.7"), file("a.bin", "", &[0, 1, 2])] {
            assert!(describe(&s, &[f]).contains("содержимое недоступно"));
        }
    }

    #[test]
    fn long_file_is_cut_with_a_note() {
        let long = "я".repeat(MAX_CHARS + 10);
        let t = describe(&AppSettings::default(), &[file("l.txt", "", long.as_bytes())]);
        assert!(t.contains("показано"));
    }

    #[test]
    fn size_limit_applies() {
        let mut s = AppSettings::default();
        s.devices.max_attachment_mb = 1;
        let t = describe(&s, &[file("l.txt", "", &vec![b'a'; 2_000_000])]);
        assert!(t.contains("больше 1 МБ"));
    }
}
