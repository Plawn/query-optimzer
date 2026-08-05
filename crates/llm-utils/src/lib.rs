use anyhow::{anyhow, Context, Result};
use async_openai::{
    config::Config,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, ChatCompletionResponseFormat,
        ChatCompletionResponseFormatType, CreateChatCompletionRequestArgs,
    },
    Client,
};
use serde::de::DeserializeOwned;

/// Extract the first valid JSON object from a string.
///
/// Useful for parsing LLM responses that may contain markdown or extra text
/// around the JSON payload.
pub fn extract_json(content: &str) -> Result<String> {
    let start = content
        .find('{')
        .ok_or_else(|| anyhow!("No JSON start found"))?;
    let end = content
        .rfind('}')
        .ok_or_else(|| anyhow!("No JSON end found"))?;
    if start >= end {
        return Err(anyhow!("Malformed JSON boundaries"));
    }
    Ok(content[start..=end].to_string())
}

/// Send a chat completion request and return the raw response content.
pub async fn send_chat_completion<C: Config>(
    client: &Client<C>,
    system_prompt: String,
    user_content: String,
) -> Result<String> {
    let request = CreateChatCompletionRequestArgs::default()
        .messages(vec![
            ChatCompletionRequestMessage::System(
                ChatCompletionRequestSystemMessageArgs::default()
                    .content(system_prompt)
                    .build()?,
            ),
            ChatCompletionRequestMessage::User(
                ChatCompletionRequestUserMessageArgs::default()
                    .content(user_content)
                    .build()?,
            ),
        ])
        .response_format(ChatCompletionResponseFormat {
            r#type: ChatCompletionResponseFormatType::JsonObject,
        })
        .temperature(0.2_f32)
        .build()?;

    let response = client
        .chat()
        .create(request)
        .await
        .context("LLM API Error")?;

    let content = response
        .choices
        .first()
        .context("No response from LLM")?
        .message
        .content
        .clone()
        .unwrap_or_default();

    Ok(content)
}

/// Send a chat completion request and parse the response as JSON into type `T`.
///
/// Extracts the JSON object from the response (handling any surrounding text)
/// and deserializes it.
pub async fn send_chat_completion_json<C: Config, T: DeserializeOwned>(
    client: &Client<C>,
    system_prompt: String,
    user_content: String,
) -> Result<T> {
    let content = send_chat_completion(client, system_prompt, user_content).await?;
    let clean = extract_json(&content)?;
    serde_json::from_str(&clean)
        .map_err(|e| anyhow!("JSON Parse Error: {}. Raw: {}", e, content))
}
