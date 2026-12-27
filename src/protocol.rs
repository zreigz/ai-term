use serde::{Deserialize, Serialize};

pub enum PtyInput {
    Bytes(Vec<u8>),
    Resize {
        rows: u16,
        cols: u16,
    },
    #[cfg(target_os = "linux")]
    ObserveCwd(crossbeam_channel::Sender<Option<String>>),
}

pub enum AiCommand {
    Prompt(AiRequest),
    Cancel,
    TestConnection(ProviderProfile),
    FetchOllamaModels { base_url: String },
}

pub struct AiRequest {
    pub profile: ProviderProfile,
    pub prompt: String,
    pub terminal_context: String,
    pub cwd: Option<String>,
}

pub enum AiEvent {
    Token(String),
    Done,
    Error(String),
    ConnectionResult {
        profile: ProviderProfile,
        result: Result<String, String>,
    },
    OllamaModels(Result<Vec<String>, String>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderProfile {
    pub name: String,
    #[serde(flatten)]
    pub backend: Backend,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Backend {
    GenAi(GenAi),
    Cli(Cli),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Ollama,
    OpenAI,
    Anthropic,
    Gemini,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GenAi {
    pub provider: Provider,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub is_local: bool,
}

impl Default for GenAi {
    fn default() -> Self {
        Self {
            provider: Provider::Ollama,
            model: "qwen2.5-coder:7b".into(),
            base_url: Some("http://localhost:11434".into()),
            api_key_env: None,
            is_local: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMode {
    #[default]
    Stdin,
    Arg,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cli {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub input_mode: InputMode,
    #[serde(default)]
    pub strip_ansi: bool,
}
