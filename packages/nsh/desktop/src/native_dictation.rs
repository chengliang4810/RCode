use crate::{
    core_host::CoreHost,
    native_http::{Reply, json_reply},
    runtime_settings::speech_config,
    volcengine_voice::{ASR_MAX_BYTES, ASR_PCM_SAMPLE_RATE, build_wav_pcm16le},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    Request,
    body::{Bytes, Incoming},
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::Semaphore,
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::create_response_with_body,
        protocol::{Role, WebSocketConfig},
    },
};

const INVALID: &str = "invalid_audio";
const FAILED: &str = "transcription_failed";
const UNCONFIGURED: &str = "stt_not_configured";
pub(crate) const LOCAL_UNSUPPORTED: &str = "local_unsupported";
const LOCAL_NOT_INSTALLED: &str = "local_not_installed";
const LOCAL_LANGUAGE_UNSUPPORTED: &str = "local_language_unsupported";
const MAX_WAV: usize = ASR_MAX_BYTES + 44;
static SLOTS: Semaphore = Semaphore::const_new(4);
type Outcome<T> = Result<T, &'static str>;

fn local_available(languages: &[String]) -> Outcome<()> {
    if !cfg!(windows) {
        return Err(LOCAL_UNSUPPORTED);
    }
    if languages.is_empty() {
        return Err(LOCAL_NOT_INSTALLED);
    }
    Ok(())
}

pub(crate) fn local_language(language: &str) -> Outcome<String> {
    let languages = crate::local_speech::languages();
    local_available(&languages)?;
    crate::local_speech::match_language(&languages, language).ok_or(LOCAL_LANGUAGE_UNSUPPORTED)
}

pub(crate) async fn model_request(method: &str, path: &str) -> Option<Value> {
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    if method == "GET" && route == "/api/dictation/status" {
        let mut providers =
            url::form_urlencoded::parse(query.as_bytes()).filter(|(name, _)| name == "provider");
        if providers.next().is_some_and(|(_, value)| value != "local") || providers.next().is_some()
        {
            return Some(json!({"status":400,"body":{"code":"invalid_dictation_provider"}}));
        }
        let Ok(languages) = tokio::task::spawn_blocking(crate::local_speech::languages).await
        else {
            return Some(json!({"status":503,"body":{"code":"speech_recognition_failed"}}));
        };
        let available = local_available(&languages);
        let mut body = json!({"provider":"local","supported":available.is_ok(),"languages":languages,"models":[]});
        if cfg!(windows) {
            body["engine"] = json!("sapi");
        }
        if let Err(code) = available {
            body["code"] = json!(code);
        }
        return Some(json!({"status":200,"body":body}));
    }
    let model = route.strip_prefix("/api/dictation/models/")?;
    let id = match method {
        "POST" => model.strip_suffix("/download")?,
        "DELETE" => model,
        _ => return None,
    };
    if id.is_empty() || id.contains('/') {
        return None;
    }
    Some(json!({"status":501,"body":{"code":LOCAL_UNSUPPORTED,"error":LOCAL_UNSUPPORTED}}))
}

async fn settings(host: &CoreHost) -> Outcome<Value> {
    let app = host.open().await.map_err(|_| UNCONFIGURED)?.app.clone();
    tokio::task::spawn_blocking(move || {
        let config = app
            .settings("GET", &Value::Null)
            .map_err(|_| UNCONFIGURED)?;
        speech_config(app.sessions.config_dir(), &config, None).map_err(|_| UNCONFIGURED)
    })
    .await
    .map_err(|_| UNCONFIGURED)?
}
fn post(url: &str, headers: &[(&str, &str)], data: &[u8], seconds: u64) -> Outcome<Value> {
    let endpoint = url::Url::parse(url).map_err(|_| FAILED)?;
    let proxy = gcode_network::proxy_for(&endpoint)
        .as_deref()
        .map(ureq::Proxy::new)
        .transpose()
        .map_err(|_| FAILED)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(proxy)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut request = agent.post(url);
    for &(key, value) in headers {
        request = request.header(key, value);
    }
    let mut response = request.send(data).map_err(|_| FAILED)?;
    if !response.status().is_success() {
        return Err(FAILED);
    }
    if let Some(code) = response.headers().get("x-api-status-code") {
        match code.to_str().map_err(|_| FAILED)? {
            "20000000" => {}
            "20000003" => return Ok(json!({"result":{"text":""}})),
            _ => return Err(FAILED),
        }
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|_| FAILED)?;
    if bytes.len() > 1_048_576 {
        return Err(FAILED);
    }
    serde_json::from_slice(&bytes).map_err(|_| FAILED)
}
fn field<'a>(data: &'a Value, k: &str) -> Outcome<&'a str> {
    data[k]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(UNCONFIGURED)
}
fn issue(config: &Value) -> Outcome<Value> {
    if config["sttProvider"] != "volcengine" {
        return Ok(json!({"transport":"host"}));
    }
    let response = post(
        "https://openspeech.bytedance.com/api/v1/sts/token",
        &[
            ("Content-Type", "application/json"),
            ("X-Api-Key", field(config, "apiKey")?),
        ],
        br#"{"duration":300}"#,
        15,
    )?;
    let token = response["jwt_token"]
        .as_str()
        .filter(|s| s.len() < 16384)
        .ok_or(FAILED)?;
    let payload = token.split('.').nth(1).ok_or(FAILED)?;
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).map_err(|_| FAILED)?)
            .map_err(|_| FAILED)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| FAILED)?
        .as_secs();
    let exp = claims["exp"]
        .as_u64()
        .filter(|v| *v > now + 10 && *v <= now + 360)
        .ok_or(FAILED)?;
    let aud = claims["aud"]
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(FAILED)?;
    let body = json!({"transport":"volcengine-direct","token":token,"appId":aud[0],"expiresAt":exp*1000,"resourceId":config["asrResourceId"],"asrContext":config["asrContext"]});
    crate::volcengine_voice::parse_asr_ticket(&body, (now * 1000) as f64).map_err(|_| FAILED)?;
    Ok(body)
}
pub async fn ticket(host: &CoreHost, body: &Value) -> Value {
    if body["kind"] != "asr" {
        return json!({"status":400,"body":{"error":"invalid_session_kind"}});
    }
    let Ok(config) = settings(host).await else {
        return json!({"status":503,"body":{"error":UNCONFIGURED}});
    };
    match tokio::task::spawn_blocking(move || issue(&config)).await {
        Ok(Ok(body)) => json!({"status":200,"body":body}),
        Ok(Err(UNCONFIGURED)) => json!({"status":400,"body":{"error":UNCONFIGURED}}),
        _ => json!({"status":502,"body":{"error":"speech_session_failed"}}),
    }
}
fn validate(config: &Value) -> Outcome<()> {
    match config["sttProvider"].as_str() {
        Some("openai-compatible") => {
            field(config, "sttServerUrl")?;
            field(config, "sttModel")?;
        }
        Some("volcengine") => {
            field(config, "apiKey")?;
        }
        Some("local") => (),
        _ => return Err(UNCONFIGURED),
    }
    Ok(())
}
fn recognize(config: &Value, wav: &[u8], cancelled: Arc<AtomicBool>) -> Outcome<String> {
    validate(config)?;
    if wav.len() <= 44
        || wav.len() > MAX_WAV
        || !wav.len().is_multiple_of(2)
        || wav[..44]
            != build_wav_pcm16le(&wav[44..], ASR_PCM_SAMPLE_RATE).map_err(|_| INVALID)?[..44]
    {
        return Err(INVALID);
    }
    if config["sttProvider"] == "local" {
        let language = local_language(config["sttLanguage"].as_str().unwrap_or_default())?;
        return crate::local_speech::transcribe_cancelable(&wav[44..], &language, cancelled);
    }
    let response = if config["sttProvider"] == "volcengine" {
        let payload = json!({"user":{"uid":"gcode"},"audio":{"data":STANDARD.encode(wav)},"request":{"model_name":"bigmodel","enable_itn":true,"enable_punc":true}});
        let result = post(
            "https://openspeech.bytedance.com/api/v3/auc/bigmodel/recognize/flash",
            &[
                ("Content-Type", "application/json"),
                ("X-Api-Key", field(config, "apiKey")?),
                ("X-Api-Resource-Id", "volc.bigasr.auc_turbo"),
                ("X-Api-Sequence", "-1"),
                ("X-Api-Request-Id", &crate::os::random_uuid()),
            ],
            payload.to_string().as_bytes(),
            60,
        )?;
        result["result"].clone()
    } else {
        let mut url = url::Url::parse(field(config, "sttServerUrl")?).map_err(|_| UNCONFIGURED)?;
        let mut segments = url.path_segments_mut().map_err(|_| UNCONFIGURED)?;
        segments.pop_if_empty().extend(["audio", "transcriptions"]);
        drop(segments);
        let boundary = crate::os::random_uuid();
        let mut data = Vec::new();
        for (key, name) in [("sttModel", "model"), ("sttLanguage", "language")] {
            if let Ok(value) = field(config, key) {
                data.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
            }
        }
        data.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
        data.extend_from_slice(wav);
        data.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let content_type = format!("multipart/form-data; boundary={boundary}");
        let mut headers = vec![("Content-Type", content_type.as_str())];
        let bearer;
        if let Ok(key) = field(config, "sttApiKey") {
            bearer = format!("Bearer {key}");
            headers.push(("Authorization", bearer.as_str()));
        }
        post(url.as_str(), &headers, &data, 60)?
    };
    response["text"]
        .as_str()
        .filter(|v| v.len() <= 65536)
        .map(str::to_owned)
        .ok_or(FAILED)
}

#[derive(Default)]
struct Cancellation(Arc<AtomicBool>);

impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

async fn infer(config: Value, wav: Vec<u8>) -> Outcome<String> {
    let permit = SLOTS.try_acquire().map_err(|_| "busy")?;
    let guard = Cancellation::default();
    let cancelled = guard.0.clone();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if cancelled.load(Ordering::Acquire) {
            return Err("cancelled");
        }
        recognize(&config, &wav, cancelled)
    })
    .await
    .map_err(|_| FAILED)?
}
pub async fn transcribe(host: &CoreHost, req: Request<Incoming>) -> Reply {
    if req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        != Some("audio/wav")
    {
        return json_reply(415, json!({"error":INVALID}));
    }
    let bytes = match timeout(
        Duration::from_secs(15),
        Limited::new(req.into_body(), MAX_WAV).collect(),
    )
    .await
    {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(_)) => return json_reply(413, json!({"error":INVALID})),
        Err(_) => return json_reply(408, json!({"error":"timeout"})),
    };
    let Ok(config) = settings(host).await else {
        return json_reply(503, json!({"error":UNCONFIGURED}));
    };
    match infer(config, bytes.to_vec()).await {
        Ok(text) => json_reply(200, json!({"transcript":text})),
        Err(error) => json_reply(
            match error {
                INVALID | UNCONFIGURED | LOCAL_LANGUAGE_UNSUPPORTED => 400,
                "busy" => 429,
                LOCAL_UNSUPPORTED | LOCAL_NOT_INSTALLED => 503,
                "no_speech" => 422,
                "timeout" => 504,
                _ => 502,
            },
            json!({"error":error}),
        ),
    }
}
struct Capture {
    id: String,
    next: i64,
    pcm: Vec<u8>,
    bytes: usize,
    started: tokio::time::Instant,
    text: String,
}
impl Capture {
    fn start(input: &Value, config: &Value) -> Outcome<Self> {
        let id = input["dictationId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .ok_or(INVALID)?;
        if input["format"] != "audio/pcm;rate=16000;bits=16;channels=1" {
            return Err(INVALID);
        }
        if let Some(provider) = input.get("provider")
            && provider != &config["sttProvider"]
        {
            return Err("settingsChanged");
        }
        validate(config)?;
        Ok(Self {
            id: id.into(),
            next: 0,
            pcm: vec![],
            bytes: 0,
            started: tokio::time::Instant::now(),
            text: String::new(),
        })
    }
    fn push(&mut self, input: &Value) -> Outcome<()> {
        let seq = input["seq"]
            .as_i64()
            .filter(|seq| *seq >= 0)
            .ok_or(INVALID)?;
        if seq < self.next {
            return Ok(());
        }
        if seq != self.next {
            return Err("missing_chunk");
        }
        let bytes = STANDARD
            .decode(input["audio"].as_str().ok_or(INVALID)?)
            .map_err(|_| INVALID)?;
        if bytes.is_empty()
            || !bytes.len().is_multiple_of(2)
            || self.bytes + bytes.len() > ASR_MAX_BYTES
        {
            return Err(INVALID);
        }
        self.bytes += bytes.len();
        self.pcm.extend_from_slice(&bytes);
        self.next += 1;
        Ok(())
    }
    fn append(&mut self, chunk: String) {
        let chunk = chunk.trim();
        if !chunk.is_empty() {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(chunk);
        }
    }
    fn wav(&mut self) -> Outcome<Option<Vec<u8>>> {
        let samples = std::mem::take(&mut self.pcm);
        if samples
            .as_chunks::<2>()
            .0
            .iter()
            .all(|&s| i16::from_le_bytes(s).unsigned_abs() < 300)
        {
            return Ok(None);
        }
        Ok(Some(
            build_wav_pcm16le(&samples, ASR_PCM_SAMPLE_RATE).map_err(|_| INVALID)?,
        ))
    }
}

async fn send<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    value: Value,
) -> Outcome<()> {
    timeout(
        Duration::from_secs(5),
        socket.send(Message::Text(value.to_string().into())),
    )
    .await
    .map_err(|_| FAILED)?
    .map_err(|_| FAILED)
}

static CONNECTIONS: Semaphore = Semaphore::const_new(8);
async fn listen<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>,
    config: Value,
    valid: impl Fn() -> bool,
) {
    let mut id = String::new();
    let result: Outcome<()> = async {
        let _slot = CONNECTIONS.try_acquire().map_err(|_| "busy")?;
        if !valid() {
            return Err("unauthorized");
        }
        send(&mut socket, json!({"type":"ready"})).await?;
        let mut capture: Option<Capture> = None;
        let mut pending = None;
        let mut finishing = false;
        let mut last = tokio::time::Instant::now();
        loop {
            if !valid() {
                return Err("unauthorized");
            }
            if let Some(current) = capture.as_mut() {
                if current.started.elapsed() > Duration::from_secs(130) {
                    return Err("timeout");
                }
                if pending.is_none()
                    && (finishing
                        || (current.pcm.len() >= 480_000
                            && config["sttProvider"] == "openai-compatible"))
                {
                    if let Some(wav) = current.wav()? {
                        pending = Some(Box::pin(infer(config.clone(), wav)));
                    } else if finishing {
                        send(
                            &mut socket,
                            json!({"type":"final","dictationId":id,"text":current.text}),
                        )
                        .await?;
                        return Ok(());
                    }
                }
            }
            let interval = if pending.is_some() && config["sttProvider"] == "local" {
                Duration::from_millis(200)
            } else {
                Duration::from_secs(1)
            };
            let frame = tokio::select! {
                frame = socket.next() => frame,
                reply = async { pending.as_mut().unwrap().await }, if pending.is_some() => {
                    pending = None;
                    let current = capture.as_mut().ok_or(INVALID)?;
                    current.append(reply?);
                    if !valid() {
                        return Err("unauthorized");
                    }
                    if !finishing {
                        let update = json!({"type":"partial","dictationId":id,"text":current.text});
                        send(&mut socket, update).await?;
                    }
                    continue
                }
                _ = tokio::time::sleep(interval) => {
                    if !finishing && last.elapsed() > Duration::from_secs(30) {
                        return Err("timeout");
                    }
                    continue
                }
            };
            last = tokio::time::Instant::now();
            let raw = match frame {
                Some(Ok(Message::Text(raw))) => raw,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return Ok(()),
            };
            let input: Value = serde_json::from_str(&raw).map_err(|_| INVALID)?;
            let kind = input["type"].as_str().ok_or(INVALID)?;
            if kind == "ping" {
                send(&mut socket, json!({"type":"pong"})).await?;
                continue;
            }
            if kind == "start" && capture.is_none() {
                id = input["dictationId"]
                    .as_str()
                    .filter(|s| s.len() <= 256)
                    .unwrap_or_default()
                    .to_owned();
                capture = Some(Capture::start(&input, &config)?);
                if config["sttProvider"] == "local" {
                    let language = config["sttLanguage"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    tokio::task::spawn_blocking(move || local_language(&language))
                        .await
                        .map_err(|_| FAILED)??;
                }
                send(
                    &mut socket,
                    json!({"type":"ack","dictationId":id,"ackSeq":-1}),
                )
                .await?;
                continue;
            }
            let current = capture.as_mut().ok_or(INVALID)?;
            if input["dictationId"] != current.id {
                return Err(INVALID);
            }
            match kind {
                "cancel" => return Ok(()),
                "chunk" if !finishing => {
                    current.push(&input)?;
                    send(
                        &mut socket,
                        json!({"type":"ack","dictationId":id,"ackSeq":current.next-1}),
                    )
                    .await?;
                }
                "finish" if !finishing => {
                    if input["finalSeq"].as_i64() != Some(current.next - 1) {
                        return Err("missing_chunk");
                    }
                    finishing = true;
                    send(
                        &mut socket,
                        json!({"type":"finish_accepted","dictationId":id,"timeoutMs":65000}),
                    )
                    .await?;
                }
                _ => return Err(INVALID),
            }
        }
    }
    .await;
    if let Err(error) = result {
        let _=send(&mut socket,json!({"type":"error","dictationId":id,"error":error,"retryable":error==FAILED,"reasonCode":error})).await;
    }
}

pub fn upgrade(
    host: Arc<CoreHost>,
    req: Request<Incoming>,
    valid: impl Fn() -> bool + Send + Sync + 'static,
) -> Reply {
    if !valid() {
        return json_reply(401, json!({"error":"unauthorized"}));
    }
    if req
        .headers()
        .get("sec-websocket-key")
        .and_then(|k| STANDARD.decode(k.as_bytes()).ok())
        .is_none_or(|v| v.len() != 16)
    {
        return json_reply(400, json!({"error":INVALID}));
    }
    let Ok(response) = create_response_with_body(&req, || {
        Empty::<Bytes>::new()
            .map_err(|never| match never {})
            .boxed_unsync()
    }) else {
        return json_reply(400, json!({"error":INVALID}));
    };
    let upgrade = hyper::upgrade::on(req);
    tokio::spawn(async move {
        if let Ok(Ok(stream)) = timeout(Duration::from_secs(5), upgrade).await {
            let limits = WebSocketConfig::default()
                .max_message_size(Some(256 * 1024))
                .max_frame_size(Some(256 * 1024));
            let socket =
                WebSocketStream::from_raw_socket(TokioIo::new(stream), Role::Server, Some(limits))
                    .await;
            let config = settings(&host).await.unwrap_or(Value::Null);
            listen(socket, config, valid).await;
        }
    });
    response
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
    type Client = WebSocketStream<DuplexStream>;
    async fn receive(client: &mut Client) -> Value {
        let raw = timeout(Duration::from_secs(5), client.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(raw.to_text().unwrap()).unwrap()
    }
    async fn start(url: &str) -> Client {
        let (a, b) = tokio::io::duplex(16384);
        let socket = WebSocketStream::from_raw_socket(a, Role::Server, None).await;
        let mut client = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
        let config = json!({"sttProvider":"openai-compatible","sttServerUrl":url,"sttModel":"whisper-1","sttLanguage":"zh"});
        tokio::spawn(listen(socket, config, || true));
        assert_eq!(receive(&mut client).await["type"], "ready");
        send(&mut client,json!({"type":"start","dictationId":"a","format":"audio/pcm;rate=16000;bits=16;channels=1"})).await.unwrap();
        assert_eq!(receive(&mut client).await["ackSeq"], -1);
        client
    }
    #[tokio::test]
    #[cfg(windows)]
    async fn local_speech_releases_recognizer_on_cancel_disconnect_and_revocation() {
        let Some(sample) = crate::local_speech::test_audio() else {
            eprintln!("Chinese system speech sample unavailable");
            return;
        };
        let pcm = sample.repeat(ASR_MAX_BYTES / sample.len());
        for action in ["cancel", "disconnect", "revoke"] {
            let (a, b) = tokio::io::duplex(16384);
            let socket = WebSocketStream::from_raw_socket(a, Role::Server, None).await;
            let mut client = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
            let valid = Arc::new(AtomicBool::new(true));
            let access = valid.clone();
            let config = json!({"sttProvider":"local","sttLanguage":"zh-CN"});
            let server = tokio::spawn(listen(socket, config, move || {
                access.load(Ordering::Acquire)
            }));
            assert_eq!(receive(&mut client).await["type"], "ready");
            send(&mut client,json!({"type":"start","dictationId":"s","format":"audio/pcm;rate=16000;bits=16;channels=1","provider":"local"})).await.unwrap();
            assert_eq!(receive(&mut client).await["ackSeq"], -1);
            for (seq, chunk) in pcm.chunks(65536).enumerate() {
                send(&mut client,json!({"type":"chunk","seq":seq,"dictationId":"s","audio":STANDARD.encode(chunk)})).await.unwrap();
                assert_eq!(receive(&mut client).await["ackSeq"], seq);
            }
            send(
                &mut client,
                json!({"type":"finish","dictationId":"s","finalSeq":pcm.len().div_ceil(65536)-1}),
            )
            .await
            .unwrap();
            assert_eq!(receive(&mut client).await["type"], "finish_accepted");
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!server.is_finished());
            match action {
                "cancel" => send(&mut client, json!({"type":"cancel","dictationId":"s"}))
                    .await
                    .unwrap(),
                "disconnect" => drop(client),
                _ => {
                    valid.store(false, Ordering::Release);
                    assert_eq!(receive(&mut client).await["error"], "unauthorized");
                }
            }
            timeout(Duration::from_secs(2), server)
                .await
                .unwrap()
                .unwrap();
            let next = timeout(Duration::from_secs(4), async {
                loop {
                    let wav = build_wav_pcm16le(&sample, ASR_PCM_SAMPLE_RATE).unwrap();
                    let result =
                        infer(json!({"sttProvider":"local","sttLanguage":"zh-CN"}), wav).await;
                    if result != Err("busy") {
                        break result;
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .unwrap()
            .unwrap();
            assert!(next.replace(' ', "").contains("打开文件"));
            eprintln!("Local speech recognizer released after {action}");
        }
    }

    #[tokio::test]
    async fn voice_websocket_transcribes_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = start(&format!("http://{}/v1", listener.local_addr().unwrap())).await;
        let pcm = 400i16.to_le_bytes().repeat(1000);
        for _ in 0..2 {
            send(
                &mut client,
                json!({"type":"chunk","seq":0,"dictationId":"a","audio":STANDARD.encode(&pcm)}),
            )
            .await
            .unwrap();
            assert_eq!(receive(&mut client).await["ackSeq"], 0);
        }
        send(
            &mut client,
            json!({"type":"finish","dictationId":"a","finalSeq":0}),
        )
        .await
        .unwrap();
        assert_eq!(receive(&mut client).await["type"], "finish_accepted");
        let (mut socket, _) = timeout(Duration::from_secs(5), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            header.push(socket.read_u8().await.unwrap());
        }
        let headers = String::from_utf8(header).unwrap().to_ascii_lowercase();
        assert!(headers.starts_with("post /v1/audio/transcriptions "));
        let size: usize = headers
            .lines()
            .find_map(|v| v.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut body = vec![0; size];
        socket.read_exact(&mut body).await.unwrap();
        let wav = build_wav_pcm16le(&pcm, ASR_PCM_SAMPLE_RATE).unwrap();
        assert!(body.windows(wav.len()).any(|window| window == wav));
        assert!(String::from_utf8_lossy(&body).contains("whisper-1"));
        let text = json!({"text":"你好"}).to_string();
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(
            receive(&mut client).await,
            json!({"type":"final","dictationId":"a","text":"你好"})
        );
    }
    #[tokio::test]
    async fn voice_websocket_rejects_missing_audio() {
        let mut client = start("http://127.0.0.1:1/v1").await;
        send(
            &mut client,
            json!({"type":"finish","dictationId":"a","finalSeq":1}),
        )
        .await
        .unwrap();
        assert_eq!(receive(&mut client).await["error"], "missing_chunk");
    }
}
