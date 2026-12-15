use std::sync::{Arc, Mutex};

use nsh_engine::HostChannel;
#[cfg(any(windows, target_os = "macos"))]
use serde_json::Value;
use serde_json::json;
use tokio::runtime::Handle;

use crate::bridge::BridgeState;
use crate::core_host::CoreHost;
#[cfg(any(windows, target_os = "macos"))]
const ALLOWED_ASR_PROVIDERS: [&str; 3] = ["local", "openai-compatible", "volcengine"];
const MAX_ASR_SECONDS: u64 = 60;
const MAX_ASR_BYTES: usize = 1_920_000;

#[derive(Clone)]
pub(crate) struct VoiceInvalidator {
    host: HostChannel,
    #[cfg(any(windows, target_os = "macos"))]
    asr: Arc<Mutex<asr::AsrManager>>,
}

impl VoiceInvalidator {
    pub(crate) fn invalidate_speech(&self) {
        let _ = self.host.send("voiceSettings.changed", json!({}));
    }

    pub(crate) fn invalidate_all(&self) {
        self.invalidate_speech();
        #[cfg(any(windows, target_os = "macos"))]
        {
            let taken = {
                let mut mgr = self.asr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.take_active()
            };
            if let Some((owner, revision, session)) = taken {
                std::thread::spawn(move || {
                    session.abort_all(true);
                });
                let _ = self.host.send(
                    "voiceRecognition.invalidated",
                    json!({ "owner": owner, "revision": revision }),
                );
            }
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn extract_http_error(status: u16, bytes: &[u8]) -> String {
    if let Ok(val) = serde_json::from_slice::<Value>(bytes)
        && let Some(msg) = val.get("error").and_then(Value::as_str)
        && !msg.trim().is_empty()
    {
        return msg.trim().to_owned();
    }
    format!("asr_http_{status}")
}

#[cfg(target_os = "macos")]
mod mac_capture;
#[cfg(windows)]
mod win_capture;

#[cfg(any(windows, target_os = "macos"))]
mod asr {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use futures_util::{SinkExt, StreamExt};
    use gcode_relay_host::connect_websocket;
    use nsh_engine::{HostCall, HostChannel};
    use serde_json::{Value, json};
    use tokio::runtime::Handle;
    use tokio::sync::{mpsc, oneshot};
    use tokio::task::JoinHandle;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    use crate::bridge::{BridgeState, handle_async, perform_http_raw};
    use crate::os::random_uuid;
    use crate::relay::{RelayTunnel, RelayWsMessage, close_relay_ws, send_relay_ws_text};
    use crate::store::SavedConnection;
    use crate::volcengine_voice::{
        ASR_PCM_SAMPLE_RATE, VolcengineAsrTicket, build_wav_pcm16le, decode_asr_frame,
        encode_asr_frame, encode_asr_start_frame, parse_asr_settings_authority, request_asr_ticket,
    };

    use super::{ALLOWED_ASR_PROVIDERS, CoreHost, MAX_ASR_BYTES, MAX_ASR_SECONDS};

    #[cfg(target_os = "macos")]
    use super::mac_capture::AudioCapture;
    #[cfg(windows)]
    use super::win_capture::AudioCapture;
    const VOLCENGINE_ASR_CHUNK_BYTES: usize = 6_400;

    fn compute_pcm16_rms_level(pcm: &[u8]) -> f64 {
        let sample_count = pcm.len() / 2;
        if sample_count == 0 {
            return 0.0;
        }
        let mut sum_sq = 0.0_f64;
        for &pair in pcm.as_chunks::<2>().0 {
            let sample = i16::from_le_bytes(pair) as f64 / 32768.0;
            sum_sq += sample * sample;
        }
        ((sum_sq / sample_count as f64).sqrt() * 4.0).clamp(0.0, 1.0)
    }

    #[cfg(test)]
    pub(super) fn compute_pcm16_rms_level_for_test(pcm: &[u8]) -> f64 {
        compute_pcm16_rms_level(pcm)
    }

    #[cfg(test)]
    mod proxy_tests;

    enum DictationWsOutbound {
        Text(String),
        Binary(Vec<u8>),
        Close,
    }

    struct DictationWsClient {
        tx: mpsc::UnboundedSender<DictationWsOutbound>,
        rx: mpsc::UnboundedReceiver<Option<String>>,
        io_tasks: Vec<JoinHandle<()>>,
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) async fn test_relay_dictation(connection: &SavedConnection, relay: RelayTunnel) {
        DictationWsClient::connect(connection, Some(relay))
            .await
            .unwrap();
    }

    impl DictationWsClient {
        async fn connect(
            connection: &SavedConnection,
            tunnel: Option<RelayTunnel>,
        ) -> Result<Self, String> {
            let (out_tx, mut out_rx) = mpsc::unbounded_channel::<DictationWsOutbound>();
            let (in_tx, in_rx) = mpsc::unbounded_channel::<Option<String>>();

            if let Some(relay) = tunnel {
                let token =
                    crate::stream::socket_url_token(connection, Some(relay.clone()), "dictation")
                        .await?
                        .ok_or_else(|| "dictation_url_token_required".to_owned())?;
                let (stream_id, inner, mut relay_rx) = relay
                    .open_ws("/api/dictation/ws", &format!("gcode_url_token={token}"))
                    .await
                    .map_err(|e| format!("dictation_relay_ws_connect: {e}"))?;
                let inner_writer = Arc::clone(&inner);
                let writer = tokio::spawn(async move {
                    while let Some(cmd) = out_rx.recv().await {
                        match cmd {
                            DictationWsOutbound::Text(text) => {
                                if send_relay_ws_text(&inner_writer, stream_id, &text).is_err() {
                                    break;
                                }
                            }
                            DictationWsOutbound::Binary(_) => {}
                            DictationWsOutbound::Close => {
                                close_relay_ws(&inner_writer, stream_id);
                                break;
                            }
                        }
                    }
                });
                let reader = tokio::spawn(async move {
                    while let Some(msg) = relay_rx.recv().await {
                        match msg {
                            RelayWsMessage::Text(text) => {
                                if in_tx.send(Some(text)).is_err() {
                                    break;
                                }
                            }
                            RelayWsMessage::Binary(_) => {}
                            RelayWsMessage::Closed(_) => break,
                        }
                    }
                    let _ = in_tx.send(None);
                });
                return Ok(Self {
                    tx: out_tx,
                    rx: in_rx,
                    io_tasks: vec![writer, reader],
                });
            }

            let base = connection.url.trim_end_matches('/');
            let ws_base = if let Some(rest) = base.strip_prefix("https://") {
                format!("wss://{rest}")
            } else if let Some(rest) = base.strip_prefix("http://") {
                format!("ws://{rest}")
            } else {
                return Err("invalid_dictation_url".to_owned());
            };
            let ws_url = format!("{ws_base}/api/dictation/ws");
            let mut req = ws_url
                .into_client_request()
                .map_err(|e| format!("dictation_ws_req: {e}"))?;
            if let Ok(origin_hv) = base.parse() {
                req.headers_mut().insert("Origin", origin_hv);
            }
            if !connection.token.is_empty()
                && let Ok(hv) = format!("Bearer {}", connection.token).parse()
            {
                req.headers_mut().insert("Authorization", hv);
            }

            let ws = tokio::time::timeout(Duration::from_secs(15), connect_websocket(req, None))
                .await
                .map_err(|_| "dictation_ws_connect_timeout".to_owned())?
                .map_err(|e| format!("dictation_ws_connect: {e}"))?;

            let (mut sink, mut stream) = ws.split();
            let writer = tokio::spawn(async move {
                while let Some(cmd) = out_rx.recv().await {
                    match cmd {
                        DictationWsOutbound::Text(text) => {
                            if sink.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        DictationWsOutbound::Binary(bytes) => {
                            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                                break;
                            }
                        }
                        DictationWsOutbound::Close => {
                            let _ = sink.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
            });
            let reader = tokio::spawn(async move {
                while let Some(next) = stream.next().await {
                    match next {
                        Ok(Message::Text(text)) => {
                            if in_tx.send(Some(text.to_string())).is_err() {
                                break;
                            }
                        }
                        Ok(Message::Close(_)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                let _ = in_tx.send(None);
            });

            Ok(Self {
                tx: out_tx,
                rx: in_rx,
                io_tasks: vec![writer, reader],
            })
        }

        fn send_json(&self, value: &Value) -> Result<(), String> {
            self.tx
                .send(DictationWsOutbound::Text(value.to_string()))
                .map_err(|_| "dictation_ws_closed".to_owned())
        }
    }

    struct VolcengineBinaryWs {
        tx: mpsc::UnboundedSender<DictationWsOutbound>,
        rx: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
        io_tasks: Vec<JoinHandle<()>>,
    }

    impl VolcengineBinaryWs {
        async fn connect(url: &str) -> Result<Self, String> {
            let ws = tokio::time::timeout(Duration::from_secs(20), connect_websocket(url, None))
                .await
                .map_err(|_| "volcengine_asr_connect_timeout".to_owned())?
                .map_err(|e| format!("volcengine_asr_connect: {e}"))?;
            let (out_tx, mut out_rx) = mpsc::unbounded_channel::<DictationWsOutbound>();
            let (in_tx, in_rx) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
            let (mut sink, mut stream) = ws.split();
            let writer = tokio::spawn(async move {
                while let Some(cmd) = out_rx.recv().await {
                    match cmd {
                        DictationWsOutbound::Binary(bytes) => {
                            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                                break;
                            }
                        }
                        DictationWsOutbound::Text(text) => {
                            if sink.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        DictationWsOutbound::Close => {
                            let _ = sink.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
            });
            let reader = tokio::spawn(async move {
                while let Some(next) = stream.next().await {
                    match next {
                        Ok(Message::Binary(bytes)) => {
                            if in_tx.send(Some(bytes.to_vec())).is_err() {
                                break;
                            }
                        }
                        Ok(Message::Close(_)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                let _ = in_tx.send(None);
            });
            Ok(Self {
                tx: out_tx,
                rx: in_rx,
                io_tasks: vec![writer, reader],
            })
        }

        fn send_binary(&self, bytes: Vec<u8>) -> Result<(), String> {
            self.tx
                .send(DictationWsOutbound::Binary(bytes))
                .map_err(|_| "volcengine_asr_ws_closed".to_owned())
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum AsrTransportKind {
        HostWs,
        VolcengineDirect,
        FileUpload,
    }

    pub(super) struct ActiveAsrSession {
        owner: String,
        revision: i64,
        dictation_id: String,
        provider: String,
        transport_kind: AsrTransportKind,
        connection: SavedConnection,
        tunnel: Option<RelayTunnel>,
        settings_authority: Value,
        cancelled: Arc<AtomicBool>,
        finishing: Arc<AtomicBool>,
        capture: Option<AudioCapture>,
        ws_tx: Option<mpsc::UnboundedSender<DictationWsOutbound>>,
        pump_task: Option<JoinHandle<i64>>,
        reader_task: Option<JoinHandle<()>>,
        io_tasks: Vec<JoinHandle<()>>,
        final_rx: Option<oneshot::Receiver<Result<String, String>>>,
        finish_timeout_ms: Arc<Mutex<u64>>,
        latest_partial: Arc<Mutex<String>>,
        pcm_buffer: Arc<Mutex<Vec<u8>>>,
        cached_result: Option<String>,
    }

    impl ActiveAsrSession {
        fn new_pending(
            owner: String,
            revision: i64,
            dictation_id: String,
            provider: String,
            connection: SavedConnection,
            tunnel: Option<RelayTunnel>,
            settings_authority: Value,
        ) -> Self {
            Self {
                owner,
                revision,
                dictation_id,
                provider,
                transport_kind: AsrTransportKind::FileUpload,
                connection,
                tunnel,
                settings_authority,
                cancelled: Arc::new(AtomicBool::new(false)),
                finishing: Arc::new(AtomicBool::new(false)),
                capture: None,
                ws_tx: None,
                pump_task: None,
                reader_task: None,
                io_tasks: Vec::new(),
                final_rx: None,
                finish_timeout_ms: Arc::new(Mutex::new(30_000)),
                latest_partial: Arc::new(Mutex::new(String::new())),
                pcm_buffer: Arc::new(Mutex::new(Vec::new())),
                cached_result: None,
            }
        }

        pub(super) fn abort_all(mut self, send_cancel_frame: bool) {
            self.cancelled.store(true, Ordering::SeqCst);
            if let Some(mut cap) = self.capture.take() {
                let _ = cap.stop_and_dispose(false);
            }
            if let Some(task) = self.pump_task.take() {
                task.abort();
            }
            if let Some(ws_tx) = self.ws_tx.take() {
                if send_cancel_frame && self.transport_kind == AsrTransportKind::HostWs {
                    let _ = ws_tx.send(DictationWsOutbound::Text(
                        json!({
                            "type": "cancel",
                            "dictationId": self.dictation_id,
                        })
                        .to_string(),
                    ));
                }
                let _ = ws_tx.send(DictationWsOutbound::Close);
            }
            if let Some(task) = self.reader_task.take() {
                task.abort();
            }
            for task in self.io_tasks.drain(..) {
                task.abort();
            }
            let _ = self.final_rx.take();
            if let Ok(mut buf) = self.pcm_buffer.lock() {
                buf.clear();
            }
        }
    }

    pub(super) struct AsrManager {
        active: Option<ActiveAsrSession>,
    }

    impl AsrManager {
        pub(super) fn new() -> Self {
            Self { active: None }
        }

        pub(super) fn take_active(&mut self) -> Option<(String, i64, ActiveAsrSession)> {
            let s = self.active.take()?;
            let owner = s.owner.clone();
            let rev = s.revision;
            Some((owner, rev, s))
        }
    }

    fn parse_owner_revision(call: &HostCall) -> Result<(String, i64), String> {
        let owner = call
            .data()
            .get("owner")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .ok_or_else(|| "invalid_owner".to_owned())?
            .to_owned();
        let revision = call
            .data()
            .get("revision")
            .and_then(Value::as_i64)
            .filter(|r| *r > 0)
            .ok_or_else(|| "invalid_revision".to_owned())?;
        Ok((owner, revision))
    }

    fn is_current_session(
        asr_mgr: &Arc<Mutex<AsrManager>>,
        owner: &str,
        revision: i64,
        dictation_id: &str,
    ) -> bool {
        let mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
        mgr.active.as_ref().is_some_and(|s| {
            s.owner == owner && s.revision == revision && s.dictation_id == dictation_id
        })
    }

    fn take_matching_session(
        asr_mgr: &Arc<Mutex<AsrManager>>,
        owner: &str,
        revision: i64,
    ) -> Option<ActiveAsrSession> {
        let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
        if mgr
            .active
            .as_ref()
            .is_some_and(|s| s.owner == owner && s.revision == revision)
        {
            mgr.active.take()
        } else {
            None
        }
    }

    pub(crate) async fn fetch_voice_settings(
        core: &CoreHost,
        connection: &SavedConnection,
        tunnel: Option<RelayTunnel>,
    ) -> Result<Value, String> {
        const PATH: &str = "/api/voice/settings";
        if connection.id == crate::store::LOCAL_CONNECTION_ID
            && connection.relay.is_none()
            && tunnel.is_none()
        {
            let mut response = core
                .local_request("GET", PATH, &Value::Null)
                .await
                .ok_or_else(|| "voice_settings_http_404".to_owned())?;
            let status = response["status"]
                .as_u64()
                .ok_or_else(|| "invalid_voice_settings".to_owned())?;
            if !(200..300).contains(&status) {
                return Err(format!("voice_settings_http_{status}"));
            }
            return response
                .get_mut("body")
                .filter(|body| body.is_object())
                .map(Value::take)
                .ok_or_else(|| "invalid_voice_settings".to_owned());
        }
        let (status, _, _, bytes) = perform_http_raw(
            connection,
            tunnel,
            PATH,
            "GET",
            None,
            HashMap::new(),
            15,
        )
        .await?;
        if !(200..300).contains(&status) || bytes.len() > 65_536 {
            return Err(format!("voice_settings_http_{status}"));
        }
        serde_json::from_slice::<Value>(&bytes).map_err(|_| "invalid_voice_settings".to_owned())
    }

    async fn transcribe_wav_via_host(
        connection: &SavedConnection,
        tunnel: Option<RelayTunnel>,
        pcm: &[u8],
    ) -> Result<String, String> {
        if pcm.is_empty() {
            return Ok(String::new());
        }
        let wav = build_wav_pcm16le(pcm, ASR_PCM_SAMPLE_RATE)?;
        let mut headers = HashMap::new();
        headers.insert("content-type".into(), "audio/wav".into());
        headers.insert("accept".into(), "application/json".into());
        let (status, content_type, _, bytes) = perform_http_raw(
            connection,
            tunnel,
            "/api/stt/transcribe",
            "POST",
            Some(wav),
            headers,
            90,
        )
        .await?;
        if !(200..300).contains(&status) {
            return Err(super::extract_http_error(status, &bytes));
        }
        if !content_type
            .to_ascii_lowercase()
            .starts_with("application/json")
            || bytes.len() > 131_072
        {
            return Err("stt_invalid_response".to_owned());
        }
        let val: Value =
            serde_json::from_slice(&bytes).map_err(|_| "stt_invalid_json".to_owned())?;
        let text = val
            .get("transcript")
            .and_then(Value::as_str)
            .ok_or_else(|| "stt_missing_transcript".to_owned())?;
        if text.len() > 65_536 {
            return Err("stt_transcript_too_large".to_owned());
        }
        Ok(text.to_owned())
    }

    async fn replay_volcengine_pcm(
        ticket: &VolcengineAsrTicket,
        pcm: &[u8],
    ) -> Result<String, String> {
        if pcm.is_empty() {
            return Ok(String::new());
        }
        let mut ws = VolcengineBinaryWs::connect(&ticket.speech.url).await?;
        let start_frame = encode_asr_start_frame(&ticket.context)?;
        ws.send_binary(start_frame)?;
        for chunk in pcm.chunks(VOLCENGINE_ASR_CHUNK_BYTES) {
            ws.send_binary(encode_asr_frame(chunk, true, false))?;
        }
        ws.send_binary(encode_asr_frame(&[], true, true))?;

        let mut final_text = String::new();
        let recv_res = tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(Some(raw)) = ws.rx.recv().await {
                let (maybe_text, is_final) = decode_asr_frame(&raw)?;
                if let Some(t) = maybe_text {
                    final_text = t;
                }
                if is_final {
                    return Ok(final_text);
                }
            }
            Err("volcengine_asr_ws_closed".to_owned())
        })
        .await;
        let _ = ws.tx.send(DictationWsOutbound::Close);
        for t in ws.io_tasks {
            t.abort();
        }
        match recv_res {
            Ok(res) => res,
            Err(_) => Err("dictation_finish_timeout".to_owned()),
        }
    }

    async fn connect_and_handshake_host_ws(
        connection: &SavedConnection,
        tunnel: Option<RelayTunnel>,
        dictation_id: &str,
        provider: &str,
    ) -> Result<DictationWsClient, String> {
        let mut ws = DictationWsClient::connect(connection, tunnel).await?;

        // 1) Wait for `{ "type": "ready" }`
        let ready_res = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(Some(raw)) = ws.rx.recv().await {
                let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                match val.get("type").and_then(Value::as_str) {
                    Some("ready") => return Ok(()),
                    Some("error") => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("dictation_start_failed");
                        return Err(msg.to_owned());
                    }
                    _ => {}
                }
            }
            Err("dictation_ws_closed".to_owned())
        })
        .await;
        match ready_res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                let _ = ws.tx.send(DictationWsOutbound::Close);
                for t in ws.io_tasks {
                    t.abort();
                }
                return Err(err);
            }
            Err(_) => {
                let _ = ws.tx.send(DictationWsOutbound::Close);
                for t in ws.io_tasks {
                    t.abort();
                }
                return Err("dictation_ready_timeout".to_owned());
            }
        }

        // 2) Send `start`
        let start_frame = json!({
            "type": "start",
            "dictationId": dictation_id,
            "format": "audio/pcm;rate=16000;bits=16;channels=1",
            "provider": provider,
        });
        if let Err(err) = ws.send_json(&start_frame) {
            let _ = ws.tx.send(DictationWsOutbound::Close);
            for t in ws.io_tasks {
                t.abort();
            }
            return Err(err);
        }

        // 3) Wait for `{ "type": "ack", "ackSeq": -1 }`
        let ack_res = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(Some(raw)) = ws.rx.recv().await {
                let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                if val.get("dictationId").and_then(Value::as_str) != Some(dictation_id) {
                    continue;
                }
                match val.get("type").and_then(Value::as_str) {
                    Some("ack") if val.get("ackSeq").and_then(Value::as_i64) == Some(-1) => {
                        return Ok(());
                    }
                    Some("error") => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("dictation_start_failed");
                        return Err(msg.to_owned());
                    }
                    _ => {}
                }
            }
            Err("dictation_ws_closed".to_owned())
        })
        .await;

        match ack_res {
            Ok(Ok(())) => Ok(ws),
            Ok(Err(err)) => {
                let _ = ws.tx.send(DictationWsOutbound::Close);
                for t in ws.io_tasks {
                    t.abort();
                }
                Err(err)
            }
            Err(_) => {
                let _ = ws.tx.send(DictationWsOutbound::Close);
                for t in ws.io_tasks {
                    t.abort();
                }
                Err("dictation_start_timeout".to_owned())
            }
        }
    }

    pub(super) fn register(
        host: &HostChannel,
        rt: Handle,
        bridge: Arc<Mutex<BridgeState>>,
        core: Arc<CoreHost>,
    ) -> Arc<Mutex<AsrManager>> {
        let asr_mgr = Arc::new(Mutex::new(AsrManager::new()));

        host.handle("voiceRecognition.capabilities", |call| {
            call.resolve(json!({
                "supported": true,
                "device": true,
                "host": true,
                "providers": ALLOWED_ASR_PROVIDERS,
                "maximumSeconds": MAX_ASR_SECONDS,
                "maximumBytes": MAX_ASR_BYTES,
                "streaming": true,
            }));
        });

        {
            let bridge = Arc::clone(&bridge);
            let core = Arc::clone(&core);
            let asr_mgr = Arc::clone(&asr_mgr);
            let host_ev = host.clone();
            handle_async(host, "voiceRecognition.start", rt.clone(), move |call| {
                let bridge = Arc::clone(&bridge);
                let core = Arc::clone(&core);
                let asr_mgr = Arc::clone(&asr_mgr);
                let host_ev = host_ev.clone();
                async move {
                    let (owner, revision) = match parse_owner_revision(&call) {
                        Ok(v) => v,
                        Err(err) => {
                            call.reject(err);
                            return;
                        }
                    };

                    let requested_provider = call
                        .data()
                        .get("provider")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned);
                    if let Some(ref p) = requested_provider
                        && !ALLOWED_ASR_PROVIDERS.contains(&p.as_str())
                    {
                        call.reject("invalid_provider");
                        return;
                    }
                    let streaming_requested = call
                        .data()
                        .get("streaming")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);

                    let expected_host = call.data().get("expectedHost").cloned();
                    let (connection, tunnel) = {
                        let mut st = bridge.lock().unwrap_or_else(|e| e.into_inner());
                        let res = if expected_host.is_some() {
                            st.verify_scope_and_tunnel(expected_host.as_ref(), true)
                        } else {
                            st.selected_and_tunnel()
                        };
                        match res {
                            Ok(v) => v,
                            Err(err) => {
                                call.reject(err);
                                return;
                            }
                        }
                    };

                    // Authoritative settings read & provider verification (mirrors iOS VoiceRecognitionCore).
                    let settings_json =
                        match fetch_voice_settings(&core, &connection, tunnel.clone()).await {
                            Ok(v) => v,
                            Err(err) => {
                                call.reject(err);
                                return;
                            }
                        };
                    let (resolved_provider, settings_authority) = match parse_asr_settings_authority(
                        &settings_json,
                        requested_provider.as_deref(),
                    ) {
                        Ok(v) => v,
                        Err(err) => {
                            call.reject(err);
                            return;
                        }
                    };

                    let dictation_id = random_uuid();
                    let pending = ActiveAsrSession::new_pending(
                        owner.clone(),
                        revision,
                        dictation_id.clone(),
                        resolved_provider.clone(),
                        connection.clone(),
                        tunnel.clone(),
                        settings_authority,
                    );
                    let cancelled = Arc::clone(&pending.cancelled);
                    let finishing = Arc::clone(&pending.finishing);
                    let latest_partial = Arc::clone(&pending.latest_partial);
                    let pcm_buffer = Arc::clone(&pending.pcm_buffer);
                    let finish_timeout_ms = Arc::clone(&pending.finish_timeout_ms);
                    let previous = {
                        let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
                        mgr.active.replace(pending)
                    };
                    if let Some(prev) = previous {
                        let _ = tokio::task::spawn_blocking(move || prev.abort_all(true)).await;
                    }

                    // Establish provider transport:
                    // - volcengine: direct JWT binary WS first, fallback to Host /api/dictation/ws
                    // - openai-compatible: file upload by default; if streaming=true try Host WS and fallback to file upload
                    // - local: Host /api/dictation/ws
                    enum ConnectedTransport {
                        Volcengine(VolcengineBinaryWs),
                        HostWs(DictationWsClient),
                        FileUpload,
                    }

                    let transport = if resolved_provider == "volcengine" {
                        match request_asr_ticket(&connection, tunnel.clone()).await {
                            Ok(Some(ticket)) => {
                                match VolcengineBinaryWs::connect(&ticket.speech.url).await {
                                    Ok(ws) => {
                                        let start_frame =
                                            match encode_asr_start_frame(&ticket.context) {
                                                Ok(f) => f,
                                                Err(err) => {
                                                    let _ = ws.tx.send(DictationWsOutbound::Close);
                                                    for t in ws.io_tasks {
                                                        t.abort();
                                                    }
                                                    if let Some(s) = take_matching_session(
                                                        &asr_mgr, &owner, revision,
                                                    ) {
                                                        s.abort_all(false);
                                                    }
                                                    call.reject(err);
                                                    return;
                                                }
                                            };
                                        if let Err(err) = ws.send_binary(start_frame) {
                                            let _ = ws.tx.send(DictationWsOutbound::Close);
                                            for t in ws.io_tasks {
                                                t.abort();
                                            }
                                            if let Some(s) =
                                                take_matching_session(&asr_mgr, &owner, revision)
                                            {
                                                s.abort_all(false);
                                            }
                                            call.reject(err);
                                            return;
                                        }
                                        ConnectedTransport::Volcengine(ws)
                                    }
                                    Err(err) => {
                                        if let Some(s) =
                                            take_matching_session(&asr_mgr, &owner, revision)
                                        {
                                            s.abort_all(false);
                                        }
                                        call.reject(err);
                                        return;
                                    }
                                }
                            }
                            Ok(None) => {
                                match connect_and_handshake_host_ws(
                                    &connection,
                                    tunnel.clone(),
                                    &dictation_id,
                                    &resolved_provider,
                                )
                                .await
                                {
                                    Ok(ws) => ConnectedTransport::HostWs(ws),
                                    Err(err) => {
                                        if let Some(s) =
                                            take_matching_session(&asr_mgr, &owner, revision)
                                        {
                                            s.abort_all(false);
                                        }
                                        call.reject(err);
                                        return;
                                    }
                                }
                            }
                            Err(err) => {
                                if let Some(s) = take_matching_session(&asr_mgr, &owner, revision) {
                                    s.abort_all(false);
                                }
                                call.reject(err);
                                return;
                            }
                        }
                    } else if resolved_provider == "openai-compatible" {
                        if streaming_requested {
                            match connect_and_handshake_host_ws(
                                &connection,
                                tunnel.clone(),
                                &dictation_id,
                                &resolved_provider,
                            )
                            .await
                            {
                                Ok(ws) => ConnectedTransport::HostWs(ws),
                                Err(_) => ConnectedTransport::FileUpload,
                            }
                        } else {
                            ConnectedTransport::FileUpload
                        }
                    } else {
                        match connect_and_handshake_host_ws(
                            &connection,
                            tunnel.clone(),
                            &dictation_id,
                            &resolved_provider,
                        )
                        .await
                        {
                            Ok(ws) => ConnectedTransport::HostWs(ws),
                            Err(err) => {
                                if let Some(s) = take_matching_session(&asr_mgr, &owner, revision) {
                                    s.abort_all(false);
                                }
                                call.reject(err);
                                return;
                            }
                        }
                    };

                    if cancelled.load(Ordering::SeqCst)
                        || !is_current_session(&asr_mgr, &owner, revision, &dictation_id)
                    {
                        match transport {
                            ConnectedTransport::Volcengine(ws) => {
                                let _ = ws.tx.send(DictationWsOutbound::Close);
                                for t in ws.io_tasks {
                                    t.abort();
                                }
                            }
                            ConnectedTransport::HostWs(ws) => {
                                let _ = ws.send_json(&json!({
                                    "type": "cancel",
                                    "dictationId": dictation_id,
                                }));
                                let _ = ws.tx.send(DictationWsOutbound::Close);
                                for t in ws.io_tasks {
                                    t.abort();
                                }
                            }
                            ConnectedTransport::FileUpload => {}
                        }
                        call.reject("cancelled");
                        return;
                    }

                    let capture_res = tokio::task::spawn_blocking(AudioCapture::start)
                        .await
                        .map_err(|e| format!("capture_join_failed: {e}"))
                        .and_then(|r| r);
                    let (capture, mut pcm_rx) = match capture_res {
                        Ok(v) => v,
                        Err(err) => {
                            match transport {
                                ConnectedTransport::Volcengine(ws) => {
                                    let _ = ws.tx.send(DictationWsOutbound::Close);
                                    for t in ws.io_tasks {
                                        t.abort();
                                    }
                                }
                                ConnectedTransport::HostWs(ws) => {
                                    let _ = ws.send_json(&json!({
                                        "type": "cancel",
                                        "dictationId": dictation_id,
                                    }));
                                    let _ = ws.tx.send(DictationWsOutbound::Close);
                                    for t in ws.io_tasks {
                                        t.abort();
                                    }
                                }
                                ConnectedTransport::FileUpload => {}
                            }
                            if let Some(s) = take_matching_session(&asr_mgr, &owner, revision) {
                                s.abort_all(false);
                            }
                            call.reject(err);
                            return;
                        }
                    };

                    if cancelled.load(Ordering::SeqCst)
                        || !is_current_session(&asr_mgr, &owner, revision, &dictation_id)
                    {
                        let _ = tokio::task::spawn_blocking(move || {
                            let mut cap = capture;
                            let _ = cap.stop_and_dispose(false);
                        })
                        .await;
                        match transport {
                            ConnectedTransport::Volcengine(ws) => {
                                let _ = ws.tx.send(DictationWsOutbound::Close);
                                for t in ws.io_tasks {
                                    t.abort();
                                }
                            }
                            ConnectedTransport::HostWs(ws) => {
                                let _ = ws.send_json(&json!({
                                    "type": "cancel",
                                    "dictationId": dictation_id,
                                }));
                                let _ = ws.tx.send(DictationWsOutbound::Close);
                                for t in ws.io_tasks {
                                    t.abort();
                                }
                            }
                            ConnectedTransport::FileUpload => {}
                        }
                        call.reject("cancelled");
                        return;
                    }

                    let (transport_kind, ws_tx_opt, reader_task_opt, io_tasks, final_rx_opt) =
                        match transport {
                            ConnectedTransport::Volcengine(ws) => {
                                let VolcengineBinaryWs {
                                    tx,
                                    mut rx,
                                    io_tasks,
                                } = ws;
                                let (final_tx, final_rx) = oneshot::channel();
                                let owner_r = owner.clone();
                                let host_r = host_ev.clone();
                                let asr_r = Arc::clone(&asr_mgr);
                                let cancelled_r = Arc::clone(&cancelled);
                                let finishing_r = Arc::clone(&finishing);
                                let latest_r = Arc::clone(&latest_partial);
                                let reader_task = tokio::spawn(async move {
                                    let mut final_tx = Some(final_tx);
                                    while let Some(Some(raw)) = rx.recv().await {
                                        if cancelled_r.load(Ordering::SeqCst) {
                                            return;
                                        }
                                        match decode_asr_frame(&raw) {
                                            Ok((maybe_text, is_final)) => {
                                                if let Some(text) = maybe_text {
                                                    if let Ok(mut guard) = latest_r.lock() {
                                                        *guard = text.clone();
                                                    }
                                                    if !is_final
                                                        && !finishing_r.load(Ordering::SeqCst)
                                                        && !cancelled_r.load(Ordering::SeqCst)
                                                    {
                                                        let _ = host_r.send(
                                                            "voiceRecognition.partial",
                                                            json!({
                                                                "owner": owner_r,
                                                                "revision": revision,
                                                                "text": text,
                                                            }),
                                                        );
                                                    }
                                                }
                                                if is_final {
                                                    let final_text = latest_r
                                                        .lock()
                                                        .map(|g| g.clone())
                                                        .unwrap_or_default();
                                                    if let Some(tx) = final_tx.take() {
                                                        let _ = tx.send(Ok(final_text));
                                                    }
                                                    return;
                                                }
                                            }
                                            Err(err) => {
                                                if let Some(tx) = final_tx.take() {
                                                    let _ = tx.send(Err(err));
                                                }
                                                if !finishing_r.load(Ordering::SeqCst)
                                                    && !cancelled_r.load(Ordering::SeqCst)
                                                {
                                                    if let Some(s) = take_matching_session(
                                                        &asr_r, &owner_r, revision,
                                                    ) {
                                                        let _cleanup = tokio::task::spawn_blocking(
                                                            move || {
                                                                s.abort_all(false);
                                                            },
                                                        );
                                                    }
                                                    let _ = host_r.send(
                                                        "voiceRecognition.invalidated",
                                                        json!({
                                                            "owner": owner_r,
                                                            "revision": revision,
                                                        }),
                                                    );
                                                }
                                                return;
                                            }
                                        }
                                    }
                                    if let Some(tx) = final_tx.take() {
                                        let _ = tx.send(Err("volcengine_asr_ws_closed".to_owned()));
                                    }
                                    if !finishing_r.load(Ordering::SeqCst)
                                        && !cancelled_r.load(Ordering::SeqCst)
                                    {
                                        if let Some(s) =
                                            take_matching_session(&asr_r, &owner_r, revision)
                                        {
                                            let _cleanup = tokio::task::spawn_blocking(move || {
                                                s.abort_all(false);
                                            });
                                        }
                                        let _ = host_r.send(
                                            "voiceRecognition.invalidated",
                                            json!({
                                                "owner": owner_r,
                                                "revision": revision,
                                            }),
                                        );
                                    }
                                });
                                (
                                    AsrTransportKind::VolcengineDirect,
                                    Some(tx),
                                    Some(reader_task),
                                    io_tasks,
                                    Some(final_rx),
                                )
                            }
                            ConnectedTransport::HostWs(ws) => {
                                let DictationWsClient {
                                    tx,
                                    mut rx,
                                    io_tasks,
                                } = ws;
                                let (final_tx, final_rx) = oneshot::channel();
                                let owner_r = owner.clone();
                                let did_r = dictation_id.clone();
                                let host_r = host_ev.clone();
                                let asr_r = Arc::clone(&asr_mgr);
                                let cancelled_r = Arc::clone(&cancelled);
                                let finishing_r = Arc::clone(&finishing);
                                let latest_r = Arc::clone(&latest_partial);
                                let timeout_r = Arc::clone(&finish_timeout_ms);
                                let reader_task = tokio::spawn(async move {
                                    let mut final_tx = Some(final_tx);
                                    while let Some(Some(raw)) = rx.recv().await {
                                        if cancelled_r.load(Ordering::SeqCst) {
                                            return;
                                        }
                                        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                                            continue;
                                        };
                                        if val.get("dictationId").and_then(Value::as_str)
                                            != Some(did_r.as_str())
                                        {
                                            continue;
                                        }
                                        match val.get("type").and_then(Value::as_str) {
                                            Some("partial") => {
                                                if let Some(text) =
                                                    val.get("text").and_then(Value::as_str)
                                                {
                                                    if let Ok(mut guard) = latest_r.lock() {
                                                        *guard = text.to_owned();
                                                    }
                                                    if !finishing_r.load(Ordering::SeqCst)
                                                        && !cancelled_r.load(Ordering::SeqCst)
                                                    {
                                                        let _ = host_r.send(
                                                            "voiceRecognition.partial",
                                                            json!({
                                                                "owner": owner_r,
                                                                "revision": revision,
                                                                "text": text,
                                                            }),
                                                        );
                                                    }
                                                }
                                            }
                                            Some("finish_accepted") => {
                                                if let Some(ms) =
                                                    val.get("timeoutMs").and_then(Value::as_f64)
                                                    && ms.is_finite()
                                                    && (1.0..=300_000.0).contains(&ms)
                                                    && let Ok(mut guard) = timeout_r.lock()
                                                {
                                                    *guard = (ms as u64).saturating_add(5_000);
                                                }
                                            }
                                            Some("final") => {
                                                let text = val
                                                    .get("text")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("")
                                                    .to_owned();
                                                if let Some(tx) = final_tx.take() {
                                                    let _ = tx.send(Ok(text));
                                                }
                                                return;
                                            }
                                            Some("error") => {
                                                let msg = val
                                                    .get("error")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("dictation_failed")
                                                    .to_owned();
                                                if let Some(tx) = final_tx.take() {
                                                    let _ = tx.send(Err(msg));
                                                }
                                                if !finishing_r.load(Ordering::SeqCst)
                                                    && !cancelled_r.load(Ordering::SeqCst)
                                                {
                                                    if let Some(s) = take_matching_session(
                                                        &asr_r, &owner_r, revision,
                                                    ) {
                                                        let _cleanup = tokio::task::spawn_blocking(
                                                            move || {
                                                                s.abort_all(false);
                                                            },
                                                        );
                                                    }
                                                    let _ = host_r.send(
                                                        "voiceRecognition.invalidated",
                                                        json!({
                                                            "owner": owner_r,
                                                            "revision": revision,
                                                        }),
                                                    );
                                                }
                                                return;
                                            }
                                            _ => {}
                                        }
                                    }
                                    if let Some(tx) = final_tx.take() {
                                        let _ = tx.send(Err("dictation_ws_closed".to_owned()));
                                    }
                                    if !finishing_r.load(Ordering::SeqCst)
                                        && !cancelled_r.load(Ordering::SeqCst)
                                    {
                                        if let Some(s) =
                                            take_matching_session(&asr_r, &owner_r, revision)
                                        {
                                            let _cleanup = tokio::task::spawn_blocking(move || {
                                                s.abort_all(false);
                                            });
                                        }
                                        let _ = host_r.send(
                                            "voiceRecognition.invalidated",
                                            json!({
                                                "owner": owner_r,
                                                "revision": revision,
                                            }),
                                        );
                                    }
                                });
                                (
                                    AsrTransportKind::HostWs,
                                    Some(tx),
                                    Some(reader_task),
                                    io_tasks,
                                    Some(final_rx),
                                )
                            }
                            ConnectedTransport::FileUpload => {
                                (AsrTransportKind::FileUpload, None, None, Vec::new(), None)
                            }
                        };

                    // Pump captured PCM into transport + memory buffer (for file upload / retry) and emit RMS levels.
                    let pump_task = {
                        let ws_tx = ws_tx_opt.clone();
                        let owner = owner.clone();
                        let dictation_id = dictation_id.clone();
                        let host_ev = host_ev.clone();
                        let asr_mgr = Arc::clone(&asr_mgr);
                        let cancelled = Arc::clone(&cancelled);
                        let finishing = Arc::clone(&finishing);
                        let pcm_buffer = Arc::clone(&pcm_buffer);
                        tokio::spawn(async move {
                            let started_at = Instant::now();
                            let deadline =
                                tokio::time::Instant::now() + Duration::from_secs(MAX_ASR_SECONDS);
                            let mut last_level_emit: Option<Instant> = None;
                            let mut total_bytes: usize = 0;
                            let mut seq: i64 = 0;
                            let mut last_seq: i64 = -1;
                            let mut volc_pending: Vec<u8> = Vec::new();

                            loop {
                                let next_chunk = tokio::select! {
                                    chunk = pcm_rx.recv() => chunk,
                                    _ = tokio::time::sleep_until(deadline), if !finishing.load(Ordering::SeqCst) => {
                                        if let Some(s) = take_matching_session(&asr_mgr, &owner, revision) {
                                            let _cleanup = tokio::task::spawn_blocking(move || {
                                                s.abort_all(true);
                                            });
                                        }
                                        let _ = host_ev.send(
                                            "voiceRecognition.invalidated",
                                            json!({ "owner": owner, "revision": revision }),
                                        );
                                        break;
                                    }
                                };

                                let Some(pcm) = next_chunk else {
                                    break;
                                };
                                if cancelled.load(Ordering::SeqCst) {
                                    break;
                                }
                                if pcm.is_empty() {
                                    continue;
                                }

                                let now = Instant::now();
                                if !finishing.load(Ordering::SeqCst)
                                    && (total_bytes.saturating_add(pcm.len()) > MAX_ASR_BYTES
                                        || now.duration_since(started_at)
                                            >= Duration::from_secs(MAX_ASR_SECONDS))
                                {
                                    if let Some(s) =
                                        take_matching_session(&asr_mgr, &owner, revision)
                                    {
                                        let _cleanup = tokio::task::spawn_blocking(move || {
                                            s.abort_all(true);
                                        });
                                    }
                                    let _ = host_ev.send(
                                        "voiceRecognition.invalidated",
                                        json!({ "owner": owner, "revision": revision }),
                                    );
                                    break;
                                }

                                if !finishing.load(Ordering::SeqCst) {
                                    let should_emit = last_level_emit.is_none_or(|prev| {
                                        now.duration_since(prev) >= Duration::from_millis(66)
                                    });
                                    if should_emit {
                                        last_level_emit = Some(now);
                                        let level = compute_pcm16_rms_level(&pcm);
                                        let _ = host_ev.send(
                                            "voiceRecognition.level",
                                            json!({
                                                "owner": owner,
                                                "revision": revision,
                                                "level": level,
                                            }),
                                        );
                                    }
                                }

                                if let Ok(mut buf) = pcm_buffer.lock()
                                    && buf.len().saturating_add(pcm.len()) <= MAX_ASR_BYTES
                                {
                                    buf.extend_from_slice(&pcm);
                                }
                                total_bytes = total_bytes.saturating_add(pcm.len());

                                match transport_kind {
                                    AsrTransportKind::VolcengineDirect => {
                                        if let Some(ref tx) = ws_tx {
                                            volc_pending.extend_from_slice(&pcm);
                                            while volc_pending.len() >= VOLCENGINE_ASR_CHUNK_BYTES {
                                                let chunk: Vec<u8> = volc_pending
                                                    .drain(..VOLCENGINE_ASR_CHUNK_BYTES)
                                                    .collect();
                                                if tx
                                                    .send(DictationWsOutbound::Binary(
                                                        encode_asr_frame(&chunk, true, false),
                                                    ))
                                                    .is_err()
                                                {
                                                    return last_seq;
                                                }
                                            }
                                        }
                                    }
                                    AsrTransportKind::HostWs => {
                                        if let Some(ref tx) = ws_tx {
                                            let b64 = STANDARD.encode(&pcm);
                                            let frame = json!({
                                                "type": "chunk",
                                                "dictationId": dictation_id,
                                                "seq": seq,
                                                "audio": b64,
                                            });
                                            if tx
                                                .send(DictationWsOutbound::Text(frame.to_string()))
                                                .is_err()
                                            {
                                                break;
                                            }
                                            last_seq = seq;
                                            seq += 1;
                                        }
                                    }
                                    AsrTransportKind::FileUpload => {}
                                }
                            }

                            // Flush remaining partial Volcengine PCM tail after capture stopped.
                            if transport_kind == AsrTransportKind::VolcengineDirect
                                && !cancelled.load(Ordering::SeqCst)
                                && !volc_pending.is_empty()
                                && let Some(ref tx) = ws_tx
                            {
                                let _ = tx.send(DictationWsOutbound::Binary(encode_asr_frame(
                                    &volc_pending,
                                    true,
                                    false,
                                )));
                            }

                            last_seq
                        })
                    };

                    // Install live capture + tasks into the active session.
                    let installed = {
                        let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(active) = mgr.active.as_mut()
                            && active.owner == owner
                            && active.revision == revision
                            && active.dictation_id == dictation_id
                            && !active.cancelled.load(Ordering::SeqCst)
                        {
                            active.transport_kind = transport_kind;
                            active.capture = Some(capture);
                            active.ws_tx = ws_tx_opt;
                            active.pump_task = Some(pump_task);
                            active.reader_task = reader_task_opt;
                            active.io_tasks = io_tasks;
                            active.final_rx = final_rx_opt;
                            true
                        } else {
                            let _cleanup = tokio::task::spawn_blocking(move || {
                                let mut cap = capture;
                                let _ = cap.stop_and_dispose(false);
                            });
                            pump_task.abort();
                            if let Some(tx) = ws_tx_opt {
                                if transport_kind == AsrTransportKind::HostWs {
                                    let _ = tx.send(DictationWsOutbound::Text(
                                        json!({
                                            "type": "cancel",
                                            "dictationId": dictation_id,
                                        })
                                        .to_string(),
                                    ));
                                }
                                let _ = tx.send(DictationWsOutbound::Close);
                            }
                            if let Some(t) = reader_task_opt {
                                t.abort();
                            }
                            for t in io_tasks {
                                t.abort();
                            }
                            false
                        }
                    };

                    if !installed {
                        call.reject("cancelled");
                        return;
                    }

                    call.resolve(json!({
                        "owner": owner,
                        "revision": revision,
                        "provider": resolved_provider,
                    }));
                }
            });
        }

        {
            let asr_mgr = Arc::clone(&asr_mgr);
            handle_async(host, "voiceRecognition.finish", rt.clone(), move |call| {
                let core = Arc::clone(&core);
                let asr_mgr = Arc::clone(&asr_mgr);
                async move {
                    let (owner, revision) = match parse_owner_revision(&call) {
                        Ok(v) => v,
                        Err(err) => {
                            call.reject(err);
                            return;
                        }
                    };

                    let extracted = {
                        let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
                        match mgr.active.as_mut() {
                            Some(active)
                                if active.owner == owner && active.revision == revision =>
                            {
                                if let Some(ref cached) = active.cached_result {
                                    Ok(EitherFinish::Cached(cached.clone()))
                                } else {
                                    active.finishing.store(true, Ordering::SeqCst);
                                    Ok(EitherFinish::Live(Box::new(LiveFinish {
                                        transport_kind: active.transport_kind,
                                        provider: active.provider.clone(),
                                        connection: active.connection.clone(),
                                        tunnel: active.tunnel.clone(),
                                        settings_authority: active.settings_authority.clone(),
                                        capture: active.capture.take(),
                                        pump_task: active.pump_task.take(),
                                        ws_tx: active.ws_tx.take(),
                                        reader_task: active.reader_task.take(),
                                        io_tasks: std::mem::take(&mut active.io_tasks),
                                        final_rx: active.final_rx.take(),
                                        finish_timeout_ms: Arc::clone(&active.finish_timeout_ms),
                                        dictation_id: active.dictation_id.clone(),
                                        latest_partial: Arc::clone(&active.latest_partial),
                                        pcm_buffer: Arc::clone(&active.pcm_buffer),
                                    })))
                                }
                            }
                            _ => Err("voice_recognition_not_active".to_owned()),
                        }
                    };

                    enum EitherFinish {
                        Cached(String),
                        Live(Box<LiveFinish>),
                    }
                    struct LiveFinish {
                        transport_kind: AsrTransportKind,
                        provider: String,
                        connection: SavedConnection,
                        tunnel: Option<RelayTunnel>,
                        settings_authority: Value,
                        capture: Option<AudioCapture>,
                        pump_task: Option<JoinHandle<i64>>,
                        ws_tx: Option<mpsc::UnboundedSender<DictationWsOutbound>>,
                        reader_task: Option<JoinHandle<()>>,
                        io_tasks: Vec<JoinHandle<()>>,
                        final_rx: Option<oneshot::Receiver<Result<String, String>>>,
                        finish_timeout_ms: Arc<Mutex<u64>>,
                        dictation_id: String,
                        latest_partial: Arc<Mutex<String>>,
                        pcm_buffer: Arc<Mutex<Vec<u8>>>,
                    }

                    let live = match extracted {
                        Ok(EitherFinish::Cached(text)) => {
                            call.resolve(json!({ "text": text }));
                            return;
                        }
                        Ok(EitherFinish::Live(live)) => *live,
                        Err(err) => {
                            call.reject(err);
                            return;
                        }
                    };

                    let LiveFinish {
                        transport_kind,
                        provider,
                        connection,
                        tunnel,
                        settings_authority,
                        capture,
                        pump_task,
                        ws_tx,
                        reader_task,
                        io_tasks,
                        final_rx,
                        finish_timeout_ms,
                        dictation_id,
                        latest_partial,
                        pcm_buffer,
                    } = live;

                    // 1) Stop microphone capture and flush remaining PCM frames.
                    if let Some(mut cap) = capture {
                        let result =
                            tokio::task::spawn_blocking(move || cap.stop_and_dispose(true))
                                .await
                                .map_err(|_| "microphone_thread_failed".to_owned())
                                .and_then(|x| x);
                        if let Err(error) = result {
                            if let Some(task) = pump_task {
                                task.abort();
                            }
                            if let Some(task) = reader_task {
                                task.abort();
                            }
                            for task in io_tasks {
                                task.abort();
                            }
                            let _ = take_matching_session(&asr_mgr, &owner, revision);
                            call.reject(error);
                            return;
                        }
                    }

                    // 2) Wait for pump_task to drain queued PCM chunks.
                    let final_seq = if let Some(task) = pump_task {
                        task.await.unwrap_or(-1)
                    } else {
                        -1
                    };

                    let captured_pcm = pcm_buffer.lock().map(|g| g.clone()).unwrap_or_default();

                    // Re-verify non-secret settings authority before replay/upload (mirrors iOS).
                    if transport_kind != AsrTransportKind::VolcengineDirect {
                        match fetch_voice_settings(&core, &connection, tunnel.clone()).await {
                            Ok(cur) => {
                                match parse_asr_settings_authority(&cur, Some(provider.as_str())) {
                                    Ok((_, cur_auth)) if cur_auth == settings_authority => {}
                                    Ok(_) => {
                                        if let Some(t) = reader_task {
                                            t.abort();
                                        }
                                        for t in io_tasks {
                                            t.abort();
                                        }
                                        call.reject("settingsChanged");
                                        return;
                                    }
                                    Err(err) => {
                                        if let Some(t) = reader_task {
                                            t.abort();
                                        }
                                        for t in io_tasks {
                                            t.abort();
                                        }
                                        call.reject(err);
                                        return;
                                    }
                                }
                            }
                            Err(err) => {
                                if let Some(t) = reader_task {
                                    t.abort();
                                }
                                for t in io_tasks {
                                    t.abort();
                                }
                                call.reject(err);
                                return;
                            }
                        }
                    }

                    // 3) Finalize recognition by transport kind (supports retry when ws_tx is None!).
                    let result: Result<String, String> = match transport_kind {
                        AsrTransportKind::VolcengineDirect => {
                            if let (Some(tx), Some(rx)) = (ws_tx, final_rx) {
                                let send_res = tx.send(DictationWsOutbound::Binary(
                                    encode_asr_frame(&[], true, true),
                                ));
                                let awaited = if send_res.is_ok() {
                                    match tokio::time::timeout(Duration::from_secs(30), rx).await {
                                        Ok(Ok(res)) => res,
                                        Ok(Err(_)) => Err("volcengine_asr_ws_closed".to_owned()),
                                        Err(_) => Err("dictation_finish_timeout".to_owned()),
                                    }
                                } else {
                                    Err("volcengine_asr_ws_closed".to_owned())
                                };
                                let _ = tx.send(DictationWsOutbound::Close);
                                if let Some(t) = reader_task {
                                    t.abort();
                                }
                                for t in io_tasks {
                                    t.abort();
                                }
                                awaited
                            } else {
                                // Explicit retry after prior failure: mint a fresh direct ticket & replay retained PCM.
                                match request_asr_ticket(&connection, tunnel.clone()).await {
                                    Ok(Some(ticket)) => {
                                        replay_volcengine_pcm(&ticket, &captured_pcm).await
                                    }
                                    Ok(None) => Err("volcengine_ticket_unavailable".to_owned()),
                                    Err(err) => Err(err),
                                }
                            }
                        }
                        AsrTransportKind::FileUpload => {
                            transcribe_wav_via_host(&connection, tunnel.clone(), &captured_pcm)
                                .await
                        }
                        AsrTransportKind::HostWs => {
                            if let (Some(tx), Some(mut rx)) = (ws_tx, final_rx) {
                                let finish_frame = json!({
                                    "type": "finish",
                                    "dictationId": dictation_id,
                                    "finalSeq": final_seq,
                                });
                                let send_ok = tx
                                    .send(DictationWsOutbound::Text(finish_frame.to_string()))
                                    .is_ok();
                                let awaited = if send_ok {
                                    let deadline = Instant::now() + Duration::from_secs(30);
                                    loop {
                                        let budget_ms =
                                            finish_timeout_ms.lock().map(|g| *g).unwrap_or(30_000);
                                        let effective_deadline = deadline
                                            .max(Instant::now() + Duration::from_millis(250));
                                        let wait_slice = Duration::from_millis(250)
                                            .min(Duration::from_millis(budget_ms));
                                        match tokio::time::timeout(wait_slice, &mut rx).await {
                                            Ok(Ok(res)) => break res,
                                            Ok(Err(_)) => {
                                                break Err("dictation_ws_closed".to_owned());
                                            }
                                            Err(_) => {
                                                let total_budget = Duration::from_millis(
                                                    finish_timeout_ms
                                                        .lock()
                                                        .map(|g| *g)
                                                        .unwrap_or(30_000),
                                                );
                                                if Instant::now() >= effective_deadline
                                                    && Instant::now().duration_since(
                                                        deadline - Duration::from_secs(30),
                                                    ) >= total_budget
                                                {
                                                    break Err(
                                                        "dictation_finish_timeout".to_owned()
                                                    );
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    Err("dictation_ws_closed".to_owned())
                                };
                                let _ = tx.send(DictationWsOutbound::Close);
                                if let Some(t) = reader_task {
                                    t.abort();
                                }
                                for t in io_tasks {
                                    t.abort();
                                }
                                awaited
                            } else {
                                // Explicit retry on Host WS: reconnect and replay retained PCM.
                                match connect_and_handshake_host_ws(
                                    &connection,
                                    tunnel.clone(),
                                    &dictation_id,
                                    &provider,
                                )
                                .await
                                {
                                    Ok(mut ws) => {
                                        let mut last_seq = -1i64;
                                        for (seq, chunk) in captured_pcm
                                            .chunks(VOLCENGINE_ASR_CHUNK_BYTES)
                                            .enumerate()
                                        {
                                            let frame = json!({
                                                "type": "chunk",
                                                "dictationId": dictation_id,
                                                "seq": seq,
                                                "audio": STANDARD.encode(chunk),
                                            });
                                            if ws.send_json(&frame).is_err() {
                                                break;
                                            }
                                            last_seq = seq as i64;
                                        }
                                        let _ = ws.send_json(&json!({
                                            "type": "finish",
                                            "dictationId": dictation_id,
                                            "finalSeq": last_seq,
                                        }));
                                        let replay =
                                            tokio::time::timeout(Duration::from_secs(60), async {
                                                while let Some(Some(raw)) = ws.rx.recv().await {
                                                    let Ok(val) =
                                                        serde_json::from_str::<Value>(&raw)
                                                    else {
                                                        continue;
                                                    };
                                                    if val
                                                        .get("dictationId")
                                                        .and_then(Value::as_str)
                                                        != Some(dictation_id.as_str())
                                                    {
                                                        continue;
                                                    }
                                                    match val.get("type").and_then(Value::as_str) {
                                                        Some("final") => {
                                                            return Ok(val
                                                                .get("text")
                                                                .and_then(Value::as_str)
                                                                .unwrap_or("")
                                                                .to_owned());
                                                        }
                                                        Some("error") => {
                                                            return Err(val
                                                                .get("error")
                                                                .and_then(Value::as_str)
                                                                .unwrap_or("dictation_failed")
                                                                .to_owned());
                                                        }
                                                        _ => {}
                                                    }
                                                }
                                                Err("dictation_ws_closed".to_owned())
                                            })
                                            .await;
                                        let _ = ws.tx.send(DictationWsOutbound::Close);
                                        for t in ws.io_tasks {
                                            t.abort();
                                        }
                                        match replay {
                                            Ok(res) => res,
                                            Err(_) => Err("dictation_finish_timeout".to_owned()),
                                        }
                                    }
                                    Err(err) => Err(err),
                                }
                            }
                        }
                    };

                    match result {
                        Ok(text) => {
                            let resolved = if text.is_empty() {
                                latest_partial.lock().map(|g| g.clone()).unwrap_or_default()
                            } else {
                                text
                            };
                            // Cache result and clear PCM until explicit cancel (mirrors iOS).
                            {
                                let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(active) = mgr.active.as_mut()
                                    && active.owner == owner
                                    && active.revision == revision
                                {
                                    active.cached_result = Some(resolved.clone());
                                    if let Ok(mut buf) = active.pcm_buffer.lock() {
                                        buf.clear();
                                    }
                                }
                            }
                            call.resolve(json!({ "text": resolved }));
                        }
                        Err(err) => {
                            // Keep retained PCM in active session so retry can replay without re-recording.
                            call.reject(err);
                        }
                    }
                }
            });
        }

        {
            let asr_mgr = Arc::clone(&asr_mgr);
            handle_async(host, "voiceRecognition.cancel", rt, move |call| {
                let asr_mgr = Arc::clone(&asr_mgr);
                async move {
                    let owner = call
                        .data()
                        .get("owner")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let revision = call.data().get("revision").and_then(Value::as_i64);

                    let taken = {
                        let mut mgr = asr_mgr.lock().unwrap_or_else(|e| e.into_inner());
                        let matches = match (&mgr.active, owner, revision) {
                            (Some(active), Some(o), Some(r)) => {
                                active.owner == o && active.revision == r
                            }
                            (Some(active), Some(o), None) => active.owner == o,
                            (Some(_), None, _) => true,
                            (None, _, _) => false,
                        };
                        if matches { mgr.active.take() } else { None }
                    };

                    if let Some(session) = taken {
                        let _ = tokio::task::spawn_blocking(move || {
                            session.abort_all(true);
                        })
                        .await;
                    }
                    call.resolve(Value::Null);
                }
            });
        }

        asr_mgr
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod asr {
    use std::sync::{Arc, Mutex};

    use nsh_engine::HostChannel;
    use serde_json::{Value, json};
    use tokio::runtime::Handle;

    use crate::bridge::BridgeState;

    use super::{MAX_ASR_BYTES, MAX_ASR_SECONDS};

    pub(super) fn register(host: &HostChannel, _rt: Handle, _bridge: Arc<Mutex<BridgeState>>) {
        host.handle("voiceRecognition.capabilities", |call| {
            call.resolve(json!({
                "supported": false,
                "device": false,
                "host": false,
                "providers": [],
                "maximumSeconds": MAX_ASR_SECONDS,
                "maximumBytes": MAX_ASR_BYTES,
                "streaming": false,
            }));
        });
        host.handle("voiceRecognition.start", |call| {
            call.reject("voice_recognition_unsupported");
        });
        host.handle("voiceRecognition.finish", |call| {
            call.reject("voice_recognition_unsupported");
        });
        host.handle("voiceRecognition.cancel", |call| {
            call.resolve(Value::Null);
        });
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) use asr::test_relay_dictation;

#[cfg(all(test, any(windows, target_os = "macos")))]
pub(crate) use asr::fetch_voice_settings;

pub(crate) fn register(
    host: &HostChannel,
    rt: Handle,
    bridge: Arc<Mutex<BridgeState>>,
    core: Arc<CoreHost>,
) -> VoiceInvalidator {
    // ---- voiceRecognition.* ----
    #[cfg(any(windows, target_os = "macos"))]
    let asr = asr::register(host, rt, bridge, core);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        drop(core);
        asr::register(host, rt, bridge);
    }

    VoiceInvalidator {
        host: host.clone(),
        #[cfg(any(windows, target_os = "macos"))]
        asr,
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::asr;
    #[test]
    fn pcm16_rms_level_is_normalized() {
        assert_eq!(asr::compute_pcm16_rms_level_for_test(&[]), 0.0);
        let silence = vec![0u8; 3200];
        assert_eq!(asr::compute_pcm16_rms_level_for_test(&silence), 0.0);

        let loud: Vec<u8> = std::iter::repeat_n(i16::MAX.to_le_bytes(), 160)
            .flatten()
            .collect();
        assert_eq!(asr::compute_pcm16_rms_level_for_test(&loud), 1.0);

        let quiet: Vec<u8> = std::iter::repeat_n((1638i16).to_le_bytes(), 160)
            .flatten()
            .collect();
        let level = asr::compute_pcm16_rms_level_for_test(&quiet);
        assert!(level > 0.15 && level < 0.25, "unexpected level: {level}");
    }
}
