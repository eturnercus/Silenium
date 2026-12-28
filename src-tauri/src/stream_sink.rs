use serde::Serialize;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStreamPayload {
    pub chat_id: String,
    pub delta: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStreamPayload {
    pub task_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub delta: String,
    pub done: bool,
}

pub trait TokenSink {
    fn push(&mut self, delta: &str);
    fn flush(&mut self);
    /// Characters already sent to the UI (streaming).
    fn emitted_chars(&self) -> usize;
    /// If the model produced no stream deltas, push the final text once.
    fn ensure_content(&mut self, text: &str) {
        if self.emitted_chars() == 0 && !text.trim().is_empty() {
            self.push(text);
            self.flush();
        }
    }
}

/// Не показывает вызовы инструментов: это разговор модели с программой, а не ответ.
pub struct ToolFilter<'a> {
    inner: &'a mut dyn TokenSink,
    text: String,
    sent: usize,
}

impl<'a> ToolFilter<'a> {
    pub fn new(inner: &'a mut dyn TokenSink) -> Self {
        Self { inner, text: String::new(), sent: 0 }
    }

    fn send(&mut self, finished: bool) {
        let end = crate::agent_tools::visible_len(&self.text, finished);
        if end > self.sent {
            self.inner.push(&self.text[self.sent..end]);
            self.sent = end;
        }
    }

    pub fn finish(&mut self) {
        self.send(true);
        self.inner.flush();
    }
}

impl TokenSink for ToolFilter<'_> {
    fn push(&mut self, delta: &str) {
        self.text.push_str(delta);
        self.send(false);
    }
    fn flush(&mut self) {
        self.inner.flush();
    }
    fn emitted_chars(&self) -> usize {
        self.text.len()
    }
}

pub struct StreamSink {
    app: AppHandle,
    chat_id: String,
    buffer_ms: u64,
    pending: String,
    last_flush: Instant,
    total_emitted: usize,
}

impl StreamSink {
    pub fn for_chat(app: AppHandle, chat_id: String, buffer_ms: u64) -> Self {
        Self {
            app,
            chat_id,
            buffer_ms,
            pending: String::new(),
            last_flush: Instant::now(),
            total_emitted: 0,
        }
    }
}

impl TokenSink for StreamSink {
    fn emitted_chars(&self) -> usize {
        self.total_emitted
    }

    fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.total_emitted += delta.len();
        self.pending.push_str(delta);
        let elapsed = self.last_flush.elapsed().as_millis() as u64;
        if self.buffer_ms == 0 || elapsed >= self.buffer_ms || delta.contains('\n') {
            TokenSink::flush(self);
        }
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let delta = std::mem::take(&mut self.pending);
        self.last_flush = Instant::now();
        let _ = self.app.emit(
            "chat-stream",
            ChatStreamPayload {
                chat_id: self.chat_id.clone(),
                delta,
            },
        );
    }
}

pub struct AgentStreamSink {
    app: AppHandle,
    task_id: String,
    agent_id: String,
    agent_name: String,
    buffer_ms: u64,
    pending: String,
    last_flush: Instant,
    total_emitted: usize,
}

impl AgentStreamSink {
    pub fn new(
        app: AppHandle,
        task_id: String,
        agent_id: String,
        agent_name: String,
        buffer_ms: u64,
    ) -> Self {
        Self {
            app,
            task_id,
            agent_id,
            agent_name,
            buffer_ms,
            pending: String::new(),
            last_flush: Instant::now(),
            total_emitted: 0,
        }
    }

    pub fn finish(&mut self) {
        TokenSink::flush(self);
        let _ = self.app.emit(
            "agent-stream",
            AgentStreamPayload {
                task_id: self.task_id.clone(),
                agent_id: self.agent_id.clone(),
                agent_name: self.agent_name.clone(),
                delta: String::new(),
                done: true,
            },
        );
    }
}

impl TokenSink for AgentStreamSink {
    fn emitted_chars(&self) -> usize {
        self.total_emitted
    }

    fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.total_emitted += delta.len();
        self.pending.push_str(delta);
        let elapsed = self.last_flush.elapsed().as_millis() as u64;
        if self.buffer_ms == 0 || elapsed >= self.buffer_ms {
            TokenSink::flush(self);
        }
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let delta = std::mem::take(&mut self.pending);
        self.last_flush = Instant::now();
        let _ = self.app.emit(
            "agent-stream",
            AgentStreamPayload {
                task_id: self.task_id.clone(),
                agent_id: self.agent_id.clone(),
                agent_name: self.agent_name.clone(),
                delta,
                done: false,
            },
        );
    }
}

pub const AGENT_ORCH_EVENT: &str = "agent-orchestration";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOrchestrationPayload {
    pub task_id: String,
    pub group_id: String,
    pub group_name: String,
    pub orchestration_mode: String,
    pub round: u32,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub fn emit_orchestration(app: &AppHandle, payload: AgentOrchestrationPayload) {
    let _ = app.emit(AGENT_ORCH_EVENT, payload);
}

/// Как часто накопленный текст уходит в окно: чаще перерисовывать нет смысла.
pub const STREAM_BUFFER_MS: u64 = 40;
