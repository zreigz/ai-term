use super::{Events, SYSTEM};
use crate::config::{Environment, SecretStore};
use crate::protocol::{AiEvent, GenAi, Provider};
use anyhow::{Context, Result};
use futures_util::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{ChatMessage, ChatOptions, ChatRequest, ChatStreamEvent};
use genai::resolver::{AuthData, Endpoint};
use genai::{Client, ModelIden};

fn endpoint(url: &str) -> Endpoint {
    Endpoint::from_owned(format!("{}/", url.trim_end_matches('/')))
}

fn connect(profile: &GenAi) -> Result<(Client, ModelIden, ChatOptions)> {
    let kind = match profile.provider {
        Provider::Ollama => AdapterKind::Ollama,
        // In genai 0.7 the Omlx adapter speaks OpenAI Chat Completions and supports
        // omitting Authorization entirely for a keyless custom endpoint.
        Provider::OpenAI if profile.base_url.is_some() && profile.api_key_env.is_none() => {
            AdapterKind::Omlx
        }
        Provider::OpenAI => AdapterKind::OpenAI,
        Provider::Anthropic => AdapterKind::Anthropic,
        Provider::Gemini => AdapterKind::Gemini,
    };
    let mut options = ChatOptions::default();
    let auth = match &profile.api_key_env {
        None => AuthData::None,
        Some(name) => {
            let auth = Environment.auth(name)?;
            // The native Ollama adapter only forwards explicitly supplied headers.
            if kind == AdapterKind::Ollama {
                let key = auth.single_key_value()?;
                options = options.with_extra_headers([("Authorization", format!("Bearer {key}"))]);
            }
            auth
        }
    };
    let client = Client::builder()
        .append_provider_config(
            kind,
            (profile.base_url.as_deref().map(endpoint), Some(auth)),
        )
        .build()?;
    Ok((client, ModelIden::new(kind, profile.model.clone()), options))
}

pub(super) async fn stream(profile: &GenAi, message: String, events: &Events) -> Result<()> {
    let (client, model, options) = connect(profile)?;
    let request = ChatRequest::new(vec![ChatMessage::user(message)]).with_system(SYSTEM);
    let mut stream = client
        .exec_chat_stream(model, request, Some(&options))
        .await?
        .stream;
    while let Some(event) = stream.next().await {
        if let ChatStreamEvent::Chunk(chunk) = event? {
            events.send(AiEvent::Token(chunk.content));
        }
    }
    Ok(())
}

pub(super) async fn test(profile: &GenAi) -> Result<()> {
    let (client, model, options) = connect(profile)?;
    let req = ChatRequest::new(vec![ChatMessage::user("Reply OK.")]);
    client
        .exec_chat(model, req, Some(&options.with_max_tokens(8)))
        .await
        .context("Test chat request failed")?;
    Ok(())
}

pub(super) async fn models(url: &str) -> Result<Vec<String>> {
    let client = Client::builder().build()?;
    let mut names = client
        .all_model_names(AdapterKind::Ollama, endpoint(url))
        .await?;
    names.sort();
    Ok(names)
}
