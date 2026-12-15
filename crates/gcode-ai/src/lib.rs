mod client;
mod encode;
pub mod native;
pub mod settings;
mod stream;
pub use client::{endpoints, Client};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[serde(rename = "openai-completions")]
    Chat,
    #[serde(rename = "openai-responses")]
    Responses,
    #[serde(rename = "anthropic-messages")]
    Anthropic,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Image {
    pub media_type: String,
    pub data: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Message {
    User {
        text: String,
        images: Vec<Image>,
    },
    Assistant(Reply),
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
        #[serde(default)]
        images: Vec<Image>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    pub max_output: u32,
    pub effort: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<u64>,
    pub reasoning: Option<u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    pub text: String,
    pub thinking: String,
    pub calls: Vec<ToolCall>,
    pub usage: Usage,
    pub truncated: bool,
    pub replay: Option<(Protocol, Vec<Value>)>,
}
#[derive(Clone, Debug)]
pub enum Delta {
    Text(String),
    Thinking(String),
    Arguments { index: u64, fragment: String },
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Address,
    ModelsDisabled,
    InvalidRequest,
    Transport,
    Timeout,
    Status(u16),
    ContextOverflow,
    TooLarge,
    Malformed,
    Interrupted,
    Provider,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "model request: {self:?}")
    }
}
impl std::error::Error for Error {}
