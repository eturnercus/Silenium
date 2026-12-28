//! Инструменты агентов: разбор вызова из ответа модели и то, что считается на месте.

use serde_json::{json, Map, Value};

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

/// Описание для модели: параметры с пояснениями и назначение.
pub fn describe(tool: &str) -> Option<(&'static [(&'static str, &'static str)], &'static str)> {
    Some(match tool {
        "web_search" => (&[("query", "запрос")], "поиск в интернете"),
        "file_list" => (&[("path", "папка или пусто")], "список файлов рабочей папки"),
        "file_read" => (&[("path", "имя.txt")], "прочитать файл"),
        "file_write" => (
            &[("path", "имя.txt"), ("content", "содержимое; длинное можно дать следом в блоке ```")],
            "записать файл",
        ),
        "skill_use" => (
            &[("name", "название скила из списка")],
            "открыть скил: готовые инструкции для такой задачи",
        ),
        "skill_save" => (
            &[
                ("name", "короткое название"),
                ("description", "когда применять"),
                ("instructions", "пошаговые инструкции"),
            ],
            "записать новый скил, если пользователь просит запомнить способ работы",
        ),
        "skill_file" => (&[("path", "файл")], "прочитать справочный файл скила"),
        "memory_query" => (&[("query", "что найти")], "поиск в долгой памяти"),
        "memory_save" => (&[("text", "факт")], "запомнить важный факт"),
        "delegate" => (&[("agent", "имя"), ("task", "что сделать")], "поручить часть работы коллеге"),
        "calculator" => (&[("expression", "2*(3+4)")], "точный расчёт"),
        "json_parse" => (&[("json", "текст JSON"), ("path", "/a/0")], "значение из JSON"),
        "regex" => (&[("pattern", "выражение"), ("text", "где искать")], "совпадения регулярного выражения"),
        "browser_navigate" => (&[("url", "https://…")], "открыть страницу"),
        "browser_search" => (&[("query", "запрос")], "открыть страницу поиска"),
        "browser_click" => (&[("link", "номер")], "перейти по ссылке с этим номером"),
        _ => return None,
    })
}

/// Описание инструментов для системной подсказки. Формат `<tool_call>` знают Granite, Qwen
/// и многие другие модели: свой собственный небольшие модели путают.
pub fn prompt(tools: &[String], en: bool) -> String {
    let list: Vec<String> = tools
        .iter()
        .filter_map(|t| {
            let (args, about) = describe(t)?;
            // Порядок полей важен: модель повторяет его в вызове.
            let props: Vec<String> = args
                .iter()
                .map(|(k, v)| format!("\"{k}\": {}", json!({"type": "string", "description": v})))
                .collect();
            Some(format!(
                r#"{{"name": "{t}", "description": {}, "parameters": {{"type": "object", "properties": {{{}}}}}}}"#,
                json!(about),
                props.join(", ")
            ))
        })
        .collect();
    format!(
        "You may call one tool to assist with the user query.\n\nYou are provided with function signatures \
         within <tools></tools> XML tags:\n<tools>\n{}\n</tools>\n\nFor a tool call, return a json object with \
         function name and arguments within <tool_call></tool_call> XML tags:\n<tool_call>\n\
         {{\"name\": <function-name>, \"arguments\": <args-json-object>}}\n</tool_call>\n{}",
        list.join("\n"),
        if en {
            "The result comes in the next message. If no tool is needed, just answer."
        } else {
            "Результат придёт следующим сообщением. Если инструмент не нужен, сразу отвечай."
        }
    )
}

const CALL_MARKS: [&str; 2] = ["TOOL:", "<tool_call>"];

fn line_text(line: &str) -> &str {
    line.trim_start_matches([' ', '\t', '`', '*'])
}

/// Сколько байт ответа можно показать: вызов инструмента и его возможное начало в окно не идут.
pub fn visible_len(reply: &str, finished: bool) -> usize {
    let mut start = 0;
    for line in reply.split_inclusive('\n') {
        let text = line_text(line);
        let maybe = !finished && !line.ends_with('\n') && CALL_MARKS.iter().any(|m| m.starts_with(text));
        if maybe || CALL_MARKS.iter().any(|m| text.starts_with(m)) {
            return start;
        }
        start += line.len();
    }
    reply.len()
}

/// Находит первую строку `TOOL: {"name":…,"args":…}`. Многие модели обучены формату
/// `<tool_call>{"name":…,"arguments":…}</tool_call>`, поэтому он принимается тоже.
/// Возвращает вызов и текст ответа до него.
pub fn parse_call(reply: &str) -> Option<(Result<ToolCall, String>, &str)> {
    let mut start = 0;
    for line in reply.split_inclusive('\n') {
        if let Some(rest) = CALL_MARKS.iter().find_map(|m| line_text(line).strip_prefix(m)) {
            let json_at = start + (line.len() - rest.len());
            return Some((read_call(&reply[json_at..]), reply[..start].trim()));
        }
        start += line.len();
    }
    None
}

fn read_call(text: &str) -> Result<ToolCall, String> {
    let fixed;
    let (value, after) = match first_json(text) {
        Some(found) => found,
        None => {
            fixed = escape_line_breaks(text);
            first_json(&fixed).ok_or("вызов должен быть одной строкой JSON")?
        }
    };
    let name = value["name"].as_str().ok_or("в вызове нет поля name")?.to_string();
    let args = value.get("args").or(value.get("arguments"));
    let mut args = match args {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_default(),
        Some(v) => v.clone(),
        // Небольшая модель иногда кладёт параметры рядом с именем инструмента.
        None => Value::Object(
            value.as_object().into_iter().flatten().filter(|(k, _)| *k != "name").map(|(k, v)| (k.clone(), v.clone())).collect(),
        ),
    };
    if !args.is_object() {
        args = Value::Object(Map::new());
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

/// Первое значение JSON и текст после него.
fn first_json(text: &str) -> Option<(Value, &str)> {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    let value = stream.next()?.ok()?;
    Some((value, &text[stream.byte_offset()..]))
}

/// Модели пишут многострочный текст внутри кавычек как есть, а JSON требует `\n`.
fn escape_line_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut inside, mut escaped) = (false, false);
    for c in text.chars() {
        match c {
            '\n' if inside => out.push_str("\\n"),
            '\t' if inside => out.push_str("\\t"),
            '\r' if inside => {}
            c => out.push(c),
        }
        inside ^= c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
    }
    out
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
    fn small_model_mistakes_are_understood() {
        let args = |t: &str| parse_call(t).unwrap().0.unwrap().args;
        let flat = args("<tool_call>\n{\"name\":\"skill_save\",\"description\":\"d\",\"instructions\":\"1. a\n2. \\\"b\\\"\"}");
        assert_eq!(flat, json!({"description": "d", "instructions": "1. a\n2. \"b\""}));
        assert_eq!(args("TOOL: {\"name\":\"x\",\"arguments\":\"{\\\"a\\\":1}\"}"), json!({"a": 1}));
    }

    #[test]
    fn calls_are_hidden_from_the_reader() {
        let shown = |t: &str, end| t[..visible_len(t, end)].to_string();
        assert_eq!(shown("Ищу.\n<tool_c", false), "Ищу.\n");
        assert_eq!(shown("Ищу.\n<tool_call>\n{}", true), "Ищу.\n");
        assert_eq!(shown("a < b\n<b", false), "a < b\n<b");
        assert_eq!(shown("Итог: <", true), "Итог: <");
        assert_eq!(shown("**", true), "**");
    }

    #[test]
    fn prompt_lists_valid_schemas() {
        let text = prompt(&["skill_save".into(), "нет".into()], false);
        let line = text.lines().find(|l| l.starts_with('{')).unwrap();
        let v: Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["parameters"]["properties"]["name"]["type"], "string");
        assert!(line.find("\"description\": {").unwrap() < line.find("\"instructions\"").unwrap());
    }

    #[test]
    fn json_and_regex() {
        let c = |args| ToolCall { name: String::new(), args };
        assert_eq!(json_parse(&c(json!({"json":"{\"a\":[1,2]}","path":"/a/1"}))).unwrap(), "2");
        assert_eq!(regex(&c(json!({"pattern":"\\d+","text":"a1b22"}))).unwrap(), "1\n22");
        assert!(regex(&c(json!({"pattern":"(","text":"a"}))).is_err());
    }
}
