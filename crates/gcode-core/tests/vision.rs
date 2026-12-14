mod common;

use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::{settings::Credential, Message};
use gcode_core::{Application, Submission};
use gcode_sessions::history::history;
use serde_json::json;
use std::{fs, io};
use std::{sync::Arc, time::Duration};

const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0, 3, 1,
    1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const DATA: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

#[tokio::test]
async fn text_model_rejects_images_before_admission_and_during_a_turn() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let session = app.sessions.create(&dir.0)?;
    let route = format!("/api/session/{}", session.header().id);
    let prompt = format!("{route}/prompt");
    let path = session.path().to_owned();
    drop(session);
    let snapshot = fs::read(&path)?;
    let uri = format!("data:image/png;base64,{DATA}");
    let image = json!({"id":"png","text":"inspect","files":[{"uri":uri}]});
    let reject = |err: io::Error| {
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("does not support images"));
    };
    let refused = tokio::time::timeout(
        Duration::from_secs(5),
        app.prompt("POST", &prompt, &image, |_, _| panic!("unexpected event")),
    )
    .await
    .map_err(io::Error::other)?;
    reject(refused.unwrap().unwrap_err());
    assert_eq!(fs::read(&path)?, snapshot);
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &prompt,
        &json!({"id":"png","text":"text only"}),
        move |_, event| {
            if let gcode_coding_agent::Event::Finished { error, .. } = event {
                let _ = tx.send(error);
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, _) = tokio::task::spawn_blocking(move || receive(&listener)).await??;
    for mode in ["steer", "queue"] {
        let mut queued = image.clone();
        queued["id"] = json!(mode);
        queued["delivery"] = json!(mode);
        reject(
            app.prompt("POST", &prompt, &queued, |_, _| {})
                .await
                .unwrap()
                .unwrap_err(),
        );
    }
    let inbox = app
        .prompt("GET", &format!("{route}/inbox"), &json!({}), |_, _| {})
        .await
        .unwrap()?;
    assert_eq!(inbox, json!([]));
    respond(socket, json!({"content":"done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .map_err(io::Error::other)?,
        Some(None)
    );
    assert!(!fs::read_to_string(&path)?.contains(DATA));
    Ok(())
}

#[tokio::test]
async fn text_model_omits_historical_pixels_and_reports_new_image_reads_as_errors() -> io::Result<()>
{
    let (dir, app, listener) = Project::open()?;
    fs::write(dir.0.join("red.png"), PNG)?;
    let mut session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    gcode_sessions::history::record(
        &mut session,
        &Message::User {
            text: "old photo".into(),
            images: vec![gcode_ai::Image {
                media_type: "image/png".into(),
                data: DATA.into(),
            }],
        },
    )?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (socket, request) = receive(&listener)?;
        assert!(request
            .to_string()
            .contains("image omitted: model does not support images"));
        assert!(!request.to_string().contains(DATA));
        let read = request["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["function"]["name"] == "read")
            .unwrap();
        assert_eq!(
            read["function"]["description"],
            gcode_tools::read_description(false)
        );
        respond(
            socket,
            json!({"tool_calls":[{
                "index":0,"id":"photo","type":"function",
                "function":{"name":"read","arguments":json!({"path":"red.png"}).to_string()}
            }]}),
        )?;
        let (socket, request) = receive(&listener)?;
        assert!(!request.to_string().contains(DATA));
        let result = request["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(result["role"], "tool");
        assert!(result["content"]
            .as_str()
            .unwrap()
            .contains("does not support images"));
        respond(socket, json!({"content":"unsupported"}))
    });
    let reply = app
        .submit(
            Submission {
                session,
                connection: "connection".into(),
                model: "vendor/model".into(),
                effort: None,
                input: Message::User {
                    text: "read red.png".into(),
                    images: vec![],
                },
                delivery: Delivery::Steer,
            },
            |_| {},
        )
        .await;
    server.await??;
    assert_eq!(reply?, "unsupported");
    let restored = history(&app.sessions.resume(&id)?)?;
    assert!(matches!(&restored[0], Message::User {images,..} if images[0].data==DATA));
    assert!(
        matches!(&restored[3], Message::ToolResult {is_error:true,images,..} if images.is_empty())
    );
    Ok(())
}

#[tokio::test]
async fn read_png_returns_pixels_to_vision_model_and_restores_one_user_turn() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    fs::write(dir.0.join("red.png"), PNG)?;
    {
        let mut store = app.models()?;
        let mut connection = store.connections().next().unwrap().clone();
        connection.models[0]
            .metadata
            .input_types
            .push("image".into());
        store
            .save(connection, Credential::Keep)
            .map_err(io::Error::other)?;
    }

    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (socket, request) = receive(&listener)?;
        assert!(request["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["function"]["name"] == "read"));
        assert!(!request.to_string().contains(DATA));
        let args = json!({"path":"red.png"});
        respond(
            socket,
            json!({"tool_calls":[{
                "index":0, "id":"read-png", "type":"function",
                "function":{"name":"read","arguments":args.to_string()}
            }]}),
        )?;

        let (socket, request) = receive(&listener)?;
        let messages = request["messages"].as_array().unwrap();
        let [.., tool, image] = messages.as_slice() else {
            panic!("expected tool and image messages")
        };
        assert_eq!(tool["role"], "tool");
        assert_eq!(tool["tool_call_id"], "read-png");
        assert!(!tool["content"].to_string().contains(DATA));
        assert_eq!(image["role"], "user");
        let part = image["content"]
            .as_array()
            .unwrap()
            .iter()
            .find(|part| part["type"] == "image_url")
            .expect("missing image");
        assert_eq!(
            part["image_url"]["url"],
            format!("data:image/png;base64,{DATA}")
        );
        assert_eq!(request.to_string().matches(DATA).count(), 1);
        respond(socket, json!({"content":"red"}))
    });

    let session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "Read red.png and report its color".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    let reply = app.submit(submission, |_| {}).await;
    server.await??;
    assert_eq!(reply?, "red");
    drop(app);

    let reopened = Application::open(&dir.0)?;
    let session = reopened.sessions.resume(&id)?;
    assert_eq!(session.path().extension().unwrap(), "jsonl");
    let messages = history(&session)?;
    let [Message::User { images: input, .. }, Message::Assistant(call), Message::ToolResult {
        id,
        images,
        is_error: false,
        ..
    }, Message::Assistant(answer)] = messages.as_slice()
    else {
        panic!("expected one user turn with a single tool call and reply")
    };
    assert!(input.is_empty());
    assert_eq!(call.calls.len(), 1);
    assert_eq!(call.calls[0].name, "read");
    assert_eq!(call.calls[0].id, *id);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].media_type, "image/png");
    assert_eq!(images[0].data, DATA);
    assert_eq!(answer.text, "red");
    Ok(())
}
