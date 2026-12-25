//! Инструменты агентов: разбор вызова из ответа модели и то, что считается на месте.

use serde_json::Value;

#[derive(Debug, PartialEq)]
pub struct ToolCall {
    pub name: String,
    pub args: Value,
}

impl ToolCall {
    pub fn text(&self, key: &str) -> Result<&str, String> {
        self.args[key]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("нужен параметр «{key}»"))
    }
}

/// Описание для модели: имя, пример параметров, назначение.
pub fn describe(tool: &str) -> Option<(&'static str, &'static str)> {
    Some(match tool {
        "web_search" => (r#"{"query":"…"}"#, "поиск в интернете"),
        "file_list" => (r#"{"path":""}"#, "список файлов рабочей папки"),
        "file_read" => (r#"{"path":"имя.txt"}"#, "прочитать файл"),
        "file_write" => (
            r#"{"path":"имя.txt"}"#,
            "записать файл; содержимое дай следом в блоке ```",
        ),
        "skill_file" => (r#"{"path":"файл"}"#, "прочитать справочный файл скила"),
        "memory_query" => (r#"{"query":"…"}"#, "поиск в долгой памяти"),
        "memory_save" => (r#"{"text":"…"}"#, "запомнить важный факт"),
        "delegate" => (r#"{"agent":"имя","task":"…"}"#, "поручить часть работы коллеге"),
        "calculator" => (r#"{"expression":"2*(3+4)"}"#, "точный расчёт"),
        "json_parse" => (r#"{"json":"…","path":"/a/0"}"#, "значение из JSON"),
        "regex" => (r#"{"pattern":"…","text":"…"}"#, "совпадения регулярного выражения"),
        "browser_navigate" => (r#"{"url":"https://…"}"#, "открыть страницу"),
        "browser_search" => (r#"{"query":"…"}"#, "открыть страницу поиска"),
        "browser_click" => (r#"{"link":0}"#, "перейти по ссылке с этим номером"),
        _ => return None,
    })
}

/// Находит первую строку `TOOL: {"name":…,"args":…}`. Многие модели обучены формату
/// `<tool_call>{"name":…,"arguments":…}</tool_call>`, поэтому он принимается тоже.
/// Возвращает вызов и текст ответа до него.
pub fn parse_call(reply: &str) -> Option<(Result<ToolCall, String>, &str)> {
    let mut start = 0;
    for line in reply.split_inclusive('\n') {
        let trimmed = line.trim_start_matches([' ', '\t', '`', '*']);
        if let Some(rest) = trimmed.strip_prefix("TOOL:").or_else(|| trimmed.strip_prefix("<tool_call>")) {
            let json_at = start + (line.len() - rest.len());
            return Some((read_call(&reply[json_at..]), reply[..start].trim()));
        }
        start += line.len();
    }
    None
}

fn read_call(text: &str) -> Result<ToolCall, String> {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    let value = match stream.next() {
        Some(Ok(v)) => v,
        _ => return Err("вызов должен быть одной строкой JSON".into()),
    };
    let after = &text[stream.byte_offset()..];
    let name = value["name"].as_str().ok_or("в вызове нет поля name")?.to_string();
    let mut args = value.get("args").or(value.get("arguments")).cloned().unwrap_or_default();
    if !args.is_object() {
        args = Value::Object(Default::default());
    }
    if name == "file_write" && !args["content"].is_string() {
        let block = after
            .split_once("```")
            .and_then(|(_, b)| b.split_once('\n'))
            .and_then(|(_, b)| b.rsplit_once("```"))
            .map(|(b, _)| b)
            .ok_or("после вызова нужно содержимое файла в блоке ```")?;
        args["content"] = Value::String(block.to_string());
    }
    Ok(ToolCall { name, args })
}

pub fn json_parse(call: &ToolCall) -> Result<String, String> {
    let value: Value = serde_json::from_str(call.text("json")?).map_err(|e| e.to_string())?;
    let path = call.args["path"].as_str().unwrap_or("");
    let found = value.pointer(path).ok_or("по этому пути ничего нет")?;
    serde_json::to_string_pretty(found).map_err(|e| e.to_string())
}

pub fn regex(call: &ToolCall) -> Result<String, String> {
    // Движок regex работает за линейное время, поэтому выражение модели не «повесит» программу.
    let re = regex::Regex::new(call.text("pattern")?).map_err(|e| e.to_string())?;
    let found: Vec<&str> = re
        .find_iter(call.text("text")?)
        .take(100)
        .map(|m| m.as_str())
        .collect();
    Ok(if found.is_empty() {
        "совпадений нет".into()
    } else {
        found.join("\n")
    })
}

pub fn calculate(expression: &str) -> Result<String, String> {
    let chars: Vec<char> = expression
        .replace("**", "^")
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' => '*',
            '÷' | ':' => '/',
            '−' => '-',
            ',' => '.',
            c => c,
        })
        .collect();
    let mut p = Calc { chars, pos: 0, depth: 0 };
    let value = p.sum()?;
    if p.pos < p.chars.len() {
        return Err(format!("лишний символ «{}»", p.chars[p.pos]));
    }
    if !value.is_finite() {
        return Err("результат не является числом (деление на ноль или переполнение)".into());
    }
    // 12 значащих цифр прячут погрешность двоичной дроби: 0.1+0.2 = 0.3.
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    Ok(rounded.to_string())
}

struct Calc {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

impl Calc {
    fn eat(&mut self, c: char) -> bool {
        let hit = self.chars.get(self.pos) == Some(&c);
        self.pos += hit as usize;
        hit
    }

    fn sum(&mut self) -> Result<f64, String> {
        self.depth += 1;
        if self.depth > 100 {
            return Err("слишком много вложенных скобок".into());
        }
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') {
                v -= self.product()?;
            } else {
                self.depth -= 1;
                return Ok(v);
            }
        }
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat('*') {
                v *= self.unary()?;
            } else if self.eat('/') {
                v /= self.unary()?;
            } else if self.eat('%') {
                v %= self.unary()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f64, String> {
        let mut minus = false;
        loop {
            if self.eat('-') {
                minus = !minus;
            } else if !self.eat('+') {
                break;
            }
        }
        let v = self.power()?;
        Ok(if minus { -v } else { v })
    }

    fn power(&mut self) -> Result<f64, String> {
        let base = self.atom()?;
        if !self.eat('^') {
            return Ok(base);
        }
        self.depth += 1;
        if self.depth > 100 {
            return Err("слишком длинная цепочка степеней".into());
        }
        let v = base.powf(self.unary()?);
        self.depth -= 1;
        Ok(v)
    }

    fn atom(&mut self) -> Result<f64, String> {
        if self.eat('(') {
            let v = self.sum()?;
            return if self.eat(')') { Ok(v) } else { Err("не закрыта скобка".into()) };
        }
        let start = self.pos;
        while self.chars.get(self.pos).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '.') {
            self.pos += 1;
        }
        let word: String = self.chars[start..self.pos].iter().collect();
        match word.as_str() {
            "" => Err("ожидалось число".into()),
            "pi" => Ok(std::f64::consts::PI),
            "e" => Ok(std::f64::consts::E),
            "sqrt" if self.eat('(') => {
                self.pos -= 1;
                Ok(self.atom()?.sqrt())
            }
            w if w.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                w.parse().map_err(|_| format!("не число: {w}"))
            }
            w => Err(format!("неизвестное имя «{w}»")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calculator() {
        for (e, r) in [
            ("2*(3+4)", "14"),
            ("0.1 + 0.2", "0.3"),
            ("-2^2", "-4"),
            ("2^3^2", "512"),
            ("2^-1", "0.5"),
            ("10 % 4 - -1", "3"),
            ("sqrt(16)×2", "8"),
            ("1,5/3", "0.5"),
            ("123456789*1000", "123456789000"),
        ] {
            assert_eq!(calculate(e).as_deref(), Ok(r), "{e}");
        }
        for e in ["", "1/0", "2+", "(1", "1)", "abc", "1.2.3", "inf", &"(".repeat(5000), &"2^".repeat(5000)] {
            assert!(calculate(e).is_err(), "{e:.20}");
        }
    }

    #[test]
    fn call_is_found_inside_reply() {
        let (call, before) =
            parse_call("Посчитаю.\nTOOL: {\"name\":\"calculator\",\"args\":{\"expression\":\"1+1\"}} ок").unwrap();
        assert_eq!(before, "Посчитаю.");
        assert_eq!(call.unwrap().args, json!({"expression":"1+1"}));
        let (call, _) =
            parse_call("<tool_call>\n{\"name\":\"web_search\",\"arguments\":{\"query\":\"x\"}}\n</tool_call>").unwrap();
        assert_eq!(call.unwrap().text("query"), Ok("x"));
        assert!(parse_call("Обычный ответ про TOOL: внутри строки").is_none());
        assert!(parse_call("TOOL: calculator 1+1").unwrap().0.is_err());
    }

    #[test]
    fn file_content_comes_from_code_block() {
        let reply = "TOOL: {\"name\":\"file_write\",\"args\":{\"path\":\"a.md\"}}\n```md\n# Привет\n\"кавычки\"\n```\n";
        let call = parse_call(reply).unwrap().0.unwrap();
        assert_eq!(call.args["content"], "# Привет\n\"кавычки\"\n");
        assert!(parse_call("TOOL: {\"name\":\"file_write\",\"args\":{\"path\":\"a\"}}").unwrap().0.is_err());
    }

    #[test]
    fn json_and_regex() {
        let c = |args| ToolCall { name: String::new(), args };
        assert_eq!(json_parse(&c(json!({"json":"{\"a\":[1,2]}","path":"/a/1"}))).unwrap(), "2");
        assert_eq!(regex(&c(json!({"pattern":"\\d+","text":"a1b22"}))).unwrap(), "1\n22");
        assert!(regex(&c(json!({"pattern":"(","text":"a"}))).is_err());
    }
}
