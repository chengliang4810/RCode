use gcode_ai::{Client, Message, Protocol, Request, Tool};
use serde_json::json;
use std::{env, fs, sync::atomic::AtomicBool, time::Duration};

#[tokio::test]
#[ignore = "requires a configured model connection"]
async fn live_edit() -> Result<(), Box<dyn std::error::Error>> {
    let protocol = match env::var("GCODE_TEST_PROTOCOL")?.as_str() {
        "openai-chat" | "openai-completions" => Protocol::Chat,
        "openai-responses" => Protocol::Responses,
        "anthropic-messages" => Protocol::Anthropic,
        _ => return Err("unknown protocol".into()),
    };
    let client = Client::new(
        protocol,
        &env::var("GCODE_TEST_URL")?,
        &env::var("GCODE_TEST_KEY").unwrap_or_default(),
    )?;
    let edit: Tool = serde_json::from_value(
        gcode_tools::definitions()
            .into_iter()
            .find(|t| t["name"] == "edit")
            .unwrap(),
    )?;
    let mut request=Request{model:env::var("GCODE_TEST_MODEL")?,system:"Perform the one requested edit using the provided tool, then reply DONE after success.".into(),
 messages:vec![Message::User{text:"Use edit exactly once. path=sample.rs, edits=[{\"oldText\":\"1 + 1\",\"newText\":\"2 + 2\"}].".into(),images:vec![]}],tools:vec![edit],max_output:2048,effort:None};
    let first =
        tokio::time::timeout(Duration::from_secs(75), client.stream(&request, |_| {})).await??;
    if first.truncated || first.calls.len() != 1 {
        return Err("expected one complete tool call".into());
    }
    let call = &first.calls[0];
    if call.name != "edit"
        || call.arguments
            != json!({"path":"sample.rs","edits":[{"oldText":"1 + 1","newText":"2 + 2"}]})
    {
        return Err("unexpected tool arguments".into());
    }
    let root = env::temp_dir().join(format!("gcode-live-{}", std::process::id()));
    fs::create_dir(&root)?;
    let path = root.join("sample.rs");
    fs::write(&path, "fn sum()->u32 { 1 + 1 }")?;
    let result = gcode_tools::execute(&root, &call.name, &call.arguments, &AtomicBool::new(false))?;
    assert_eq!(fs::read_to_string(&path)?, "fn sum()->u32 { 2 + 2 }");
    fs::remove_file(path)?;
    fs::remove_dir(root)?;
    let id = call.id.clone();
    request.messages.push(Message::Assistant(first));
    request.messages.push(Message::ToolResult {
        images: vec![],
        id,
        content: result["text"].as_str().unwrap().into(),
        is_error: false,
    });
    let last =
        tokio::time::timeout(Duration::from_secs(75), client.stream(&request, |_| {})).await??;
    assert!(last.calls.is_empty() && !last.truncated && last.text.contains("DONE"));
    Ok(())
}
