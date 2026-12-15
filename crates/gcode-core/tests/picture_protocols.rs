mod common;

use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::{settings::Credential, Message, Protocol};
use gcode_core::Submission;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    net::TcpStream,
};

fn wide_bitmap() -> Vec<u8> {
    let mut data = vec![0; 54 + 4096 * 10 * 3];
    let size = data.len() as u32;
    data[..2].copy_from_slice(b"BM");
    for (offset, n) in [(2, size), (10, 54), (14, 40), (18, 4096), (22, 10)] {
        data[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    data[26..30].copy_from_slice(&[1, 0, 24, 0]);
    data
}

fn answer(mut stream: TcpStream, protocol: Protocol, tool: bool) -> io::Result<()> {
    let args = json!({"path":"screen.bin"});
    let events = match protocol {
        Protocol::Chat => {
            return respond(
                stream,
                if tool {
                    json!({"tool_calls":[{"index":0,"id":"read-pixels","type":"function","function":{"name":"read","arguments":args.to_string()}}]})
                } else {
                    json!({"content":"done"})
                },
            )
        }
        Protocol::Responses => {
            let item = if tool {
                json!({"type":"function_call","call_id":"read-pixels","name":"read","arguments":args.to_string()})
            } else {
                json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]})
            };
            vec![json!({"type":"response.completed","response":{"output":[item]}})]
        }
        Protocol::Anthropic => {
            let block = if tool {
                json!({"type":"tool_use","id":"read-pixels","name":"read","input":args})
            } else {
                json!({"type":"text","text":"done"})
            };
            vec![
                json!({"type":"content_block_start","index":0,"content_block":block}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":if tool{"tool_use"}else{"end_turn"}}}),
                json!({"type":"message_stop"}),
            ]
        }
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    for event in events {
        write!(stream, "data: {event}\n\n")?;
    }
    Ok(())
}

fn check_request(protocol: Protocol, body: &Value) {
    let uri = "data:image/png;base64,iVBOR";
    let content = match protocol {
        Protocol::Chat => {
            let [.., tool, user] = body["messages"].as_array().unwrap().as_slice() else {
                panic!("missing read reply")
            };
            assert_eq!(tool["tool_call_id"], "read-pixels");
            assert_eq!(user["role"], "user");
            assert!(user["content"][1]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with(uri));
            &tool["content"]
        }
        Protocol::Responses => {
            let tool = body["input"].as_array().unwrap().last().unwrap();
            assert_eq!(tool["call_id"], "read-pixels");
            assert_eq!(tool["type"], "function_call_output");
            assert!(tool["output"][1]["image_url"]
                .as_str()
                .unwrap()
                .starts_with(uri));
            &tool["output"][0]["text"]
        }
        Protocol::Anthropic => {
            let tool = &body["messages"].as_array().unwrap().last().unwrap()["content"][0];
            assert_eq!(tool["tool_use_id"], "read-pixels");
            assert_eq!(tool["type"], "tool_result");
            assert_eq!(tool["content"][1]["source"]["media_type"], "image/png");
            assert!(tool["content"][1]["source"]["data"]
                .as_str()
                .unwrap()
                .starts_with("iVBOR"));
            &tool["content"][0]["text"]
        }
    };
    let text = content.as_str().unwrap();
    assert!(text.contains("Image 4096x10, sent 2048x5"));
    assert!(text.contains("EXIF-corrected original: x * 4096/2048, y * 10/5"));
    assert_eq!(body.to_string().matches("iVBOR").count(), 1);
}

#[tokio::test]
async fn model_receives_read_image_and_exact_original_coordinate_mapping() -> io::Result<()> {
    for protocol in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let (dir, app, listener) = Project::open()?;
        fs::write(dir.0.join("screen.bin"), wide_bitmap())?;
        let mut connection = app.models()?.connections().next().unwrap().clone();
        connection.protocol = protocol;
        connection.models[0]
            .metadata
            .input_types
            .push("image".into());
        app.models()?
            .save(connection, Credential::Clear)
            .map_err(io::Error::other)?;
        let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
            answer(receive(&listener)?.0, protocol, true)?;
            let (socket, request) = receive(&listener)?;
            check_request(protocol, &request);
            answer(socket, protocol, false)
        });
        let reply = app
            .submit(
                Submission {
                    session: app.sessions.create(&dir.0)?,
                    connection: "connection".into(),
                    model: "vendor/model".into(),
                    effort: None,
                    input: Message::User {
                        text: "Read screen.bin".into(),
                        images: vec![],
                    },
                    delivery: Delivery::Steer,
                },
                |_| {},
            )
            .await;
        server.await??;
        assert_eq!(reply?, "done");
    }
    Ok(())
}
