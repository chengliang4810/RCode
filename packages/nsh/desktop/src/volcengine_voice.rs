#![cfg(any(windows,target_os = "macos", test))]

use std::io::Read;

use flate2::read::GzDecoder;
use serde_json::{Value, json};
use url::Url;

pub(crate) const VOLCENGINE_MAX_FRAME_BYTES: usize = 1024 * 1024;
pub(crate) const ASR_PCM_SAMPLE_RATE: u32 = 16_000;
pub(crate) const ASR_MAX_BYTES: usize = 1_920_000;

const VOLCENGINE_WS_HOST: &str = "openspeech.bytedance.com";
const VOLCENGINE_ASR_WS_PATH: &str = "/api/v3/sauc/bigmodel_async";

const ASR_AUTHORITY_KEYS: [&str; 9] = [
    "sttProvider",
    "configured",
    "sttApiKeyConfigured",
    "sttServerUrl",
    "sttModel",
    "sttLocalModel",
    "sttLanguage",
    "asrResourceId",
    "asrContext",
];

#[derive(Clone, Debug)]
pub(crate) struct VolcengineSpeechTicket {
    pub(crate) url: String,
}

#[derive(Clone, Debug)]
pub(crate) struct VolcengineAsrTicket {
    pub(crate) speech: VolcengineSpeechTicket,
    pub(crate) context: String,
}

fn valid_jwt(token: &str) -> bool {
    if token.len() > 16_384 {
        return false;
    }
    let mut parts = token.split('.');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    !a.is_empty()
        && !b.is_empty()
        && !c.is_empty()
        && [a, b, c].into_iter().all(|seg| {
            seg.bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_')
        })
}

fn valid_identifier(s: &str, max_len: usize, allow_dot: bool) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.bytes().all(|ch| {
            ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_' || (allow_dot && ch == b'.')
        })
}

fn number_in_range(value: Option<&Value>, min: f64, max: f64) -> Option<f64> {
    let n = value?.as_f64()?;
    if n.is_finite() && n >= min && n <= max {
        Some(n)
    } else {
        None
    }
}

pub(crate) fn build_volcengine_ws_url(
    path: &str,
    app_id: &str,
    token: &str,
    resource_id: &str,
) -> Result<String, String> {
    let base = format!("wss://{VOLCENGINE_WS_HOST}{path}");
    let url = Url::parse_with_params(
        &base,
        &[
            ("api_app_key", app_id),
            ("api_access_key", &format!("Jwt; {token}")),
            ("api_resource_id", resource_id),
        ],
    )
    .map_err(|_| "invalid_speech_ticket_url".to_owned())?;
    Ok(url.into())
}

fn parse_speech_ticket(
    body: &Value,
    path: &str,
    now_ms: f64,
) -> Result<VolcengineSpeechTicket, String> {
    let obj = body
        .as_object()
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    if obj.get("transport").and_then(Value::as_str) != Some("volcengine-direct") {
        return Err("invalid_speech_ticket".to_owned());
    }
    let token = obj
        .get("token")
        .and_then(Value::as_str)
        .filter(|s| valid_jwt(s))
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    let app_id = obj
        .get("appId")
        .and_then(Value::as_str)
        .filter(|s| valid_identifier(s, 128, false))
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    let resource_id = obj
        .get("resourceId")
        .and_then(Value::as_str)
        .filter(|s| valid_identifier(s, 128, true))
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    let expires_at = number_in_range(obj.get("expiresAt"), now_ms + 5_000.0, now_ms + 360_000.0)
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    let _ = expires_at;
    let url = build_volcengine_ws_url(path, app_id, token, resource_id)?;
    Ok(VolcengineSpeechTicket { url })
}

pub(crate) fn parse_asr_ticket(body: &Value, now_ms: f64) -> Result<VolcengineAsrTicket, String> {
    let speech = parse_speech_ticket(body, VOLCENGINE_ASR_WS_PATH, now_ms)?;
    let obj = body
        .as_object()
        .ok_or_else(|| "invalid_speech_ticket".to_owned())?;
    let context = match obj.get("asrContext") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            if s.encode_utf16().count() > 2000 || s.contains('\0') {
                return Err("invalid_speech_ticket".to_owned());
            }
            s.trim().to_owned()
        }
        _ => return Err("invalid_speech_ticket".to_owned()),
    };
    Ok(VolcengineAsrTicket { speech, context })
}

#[cfg(any(windows,target_os = "macos"))]
pub(crate) use transport::request_asr_ticket;

#[cfg(any(windows,target_os = "macos"))]
mod transport {
    use super::{VolcengineAsrTicket, parse_asr_ticket};
    use crate::bridge::perform_http_raw;
    use crate::relay::RelayTunnel;
    use crate::store::SavedConnection;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};
    const SPEECH_TICKET_PATH: &str = "/api/voice/session";
    fn now_unix_ms() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }

    async fn request_volcengine_session(
        connection: &SavedConnection,
        tunnel: Option<RelayTunnel>,
    ) -> Result<Option<Value>, String> {
        let body_bytes = serde_json::to_vec(&json!({ "kind": "asr" }))
            .map_err(|e| format!("encode_session_body: {e}"))?;
        let mut headers = HashMap::new();
        headers.insert("content-type".into(), "application/json".into());
        headers.insert("accept".into(), "application/json".into());

        let (status, content_type, _, bytes) = perform_http_raw(
            connection,
            tunnel,
            SPEECH_TICKET_PATH,
            "POST",
            Some(body_bytes),
            headers,
            20,
        )
        .await?;

        if status == 404 {
            return Ok(None);
        }
        if status == 400 {
            let lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            if lower.contains("api key")
                || lower.contains("not configured")
                || lower.contains("server url")
                || lower.contains("select a server speech provider")
            {
                return Err("speech_not_configured".to_owned());
            }
        }
        if !(200..300).contains(&status) || bytes.len() > 65_536 {
            return Err(format!("speech_session_http_{status}"));
        }
        let ct = content_type.to_ascii_lowercase();
        if ct.contains("text/html") {
            return Ok(None);
        }
        if !ct.starts_with("application/json") {
            return Err("speech_session_invalid_mime".to_owned());
        }
        let body: Value =
            serde_json::from_slice(&bytes).map_err(|_| "speech_session_invalid_json".to_owned())?;
        if body.get("transport").and_then(Value::as_str) == Some("host") {
            return Ok(None);
        }
        Ok(Some(body))
    }

    pub(crate) async fn request_asr_ticket(
        connection: &SavedConnection,
        tunnel: Option<RelayTunnel>,
    ) -> Result<Option<VolcengineAsrTicket>, String> {
        let Some(body) = request_volcengine_session(connection, tunnel).await? else {
            return Ok(None);
        };
        parse_asr_ticket(&body, now_unix_ms()).map(Some)
    }
}

pub(crate) fn gunzip_bounded(data: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(data);
    let mut limited = decoder.take((limit as u64).saturating_add(1));
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|_| "volcengine_gunzip_failed".to_owned())?;
    if out.len() > limit {
        return Err("volcengine_frame_too_large".to_owned());
    }
    Ok(out)
}

// ---- Volcengine SAUC ASR Binary Protocol (mirrors ios/VoiceRecognitionCore.swift) ----

pub(crate) fn encode_asr_frame(payload: &[u8], audio: bool, is_final: bool) -> Vec<u8> {
    let mut frame = Vec::with_capacity(8 + payload.len());
    let byte1 = (if audio { 0x20 } else { 0x10 }) | if is_final { 0x02 } else { 0x00 };
    let byte2 = if audio { 0x00 } else { 0x10 };
    frame.extend_from_slice(&[0x11, byte1, byte2, 0x00]);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

pub(crate) fn encode_asr_start_frame(context: &str) -> Result<Vec<u8>, String> {
    let mut request = json!({
        "model_name": "bigmodel",
        "result_type": "full",
        "enable_itn": true,
        "enable_punc": true,
        "enable_nonstream": true,
        "show_utterances": true,
    });
    if !context.is_empty()
        && let Some(obj) = request.as_object_mut()
    {
        let corpus = json!({
            "context_type": "dialog_ctx",
            "context_data": [{ "text": context }],
        });
        obj.insert("corpus".into(), json!({ "context": corpus.to_string() }));
    }
    let body = json!({
        "user": { "uid": "gcode" },
        "audio": {
            "format": "pcm",
            "codec": "raw",
            "rate": ASR_PCM_SAMPLE_RATE,
            "bits": 16,
            "channel": 1,
        },
        "request": request,
    });
    let payload = serde_json::to_vec(&body).map_err(|e| format!("asr_encode_start: {e}"))?;
    Ok(encode_asr_frame(&payload, false, false))
}

pub(crate) fn decode_asr_frame(frame: &[u8]) -> Result<(Option<String>, bool), String> {
    if frame.len() < 8 || frame.len() > VOLCENGINE_MAX_FRAME_BYTES {
        return Err("asr_frame_length".to_owned());
    }
    let version = frame[0] >> 4;
    let header_words = (frame[0] & 0x0f) as usize;
    let msg_type = frame[1] >> 4;
    let flags = frame[1] & 0x0f;
    if version != 1 || header_words == 0 || msg_type != 9 {
        return Err("asr_frame_header".to_owned());
    }
    let offset = header_words * 4
        + if (flags & 1) == 0 { 0 } else { 4 }
        + if (flags & 4) == 0 { 0 } else { 4 };
    if offset + 4 > frame.len() {
        return Err("asr_frame_truncated".to_owned());
    }
    let count = u32::from_be_bytes([
        frame[offset],
        frame[offset + 1],
        frame[offset + 2],
        frame[offset + 3],
    ]) as usize;
    if count != frame.len() - offset - 4 {
        return Err("asr_frame_payload_len".to_owned());
    }
    let raw_payload = &frame[offset + 4..];
    let payload = match frame[2] & 0x0f {
        0 => raw_payload.to_vec(),
        1 => gunzip_bounded(raw_payload, VOLCENGINE_MAX_FRAME_BYTES)?,
        _ => return Err("asr_frame_compression".to_owned()),
    };
    let body: Value =
        serde_json::from_slice(&payload).map_err(|_| "asr_frame_invalid_json".to_owned())?;
    if let Some(code) = body.get("code") {
        let code_ok = match code {
            Value::Number(n) => n
                .as_i64()
                .is_some_and(|c| matches!(c, 0 | 1000 | 20_000_000)),
            Value::String(s) => matches!(s.as_str(), "0" | "1000" | "20000000"),
            _ => false,
        };
        if !code_ok {
            return Err("asr_provider_error".to_owned());
        }
    }
    if let Some(result) = body.get("result")
        && !result.is_null()
        && !result.is_object()
    {
        return Err("asr_frame_invalid_result".to_owned());
    }
    let text = match body.get("result").and_then(|r| r.get("text")) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.len() > 65_536 {
                return Err("asr_transcript_too_large".to_owned());
            }
            Some(s.clone())
        }
        _ => return Err("asr_frame_invalid_text".to_owned()),
    };
    Ok((text, (flags & 2) != 0))
}

// ---- WAV Builder + Authoritative ASR Settings Snapshot ----

pub(crate) fn build_wav_pcm16le(pcm: &[u8], sample_rate: u32) -> Result<Vec<u8>, String> {
    if !pcm.len().is_multiple_of(2) || pcm.len() > ASR_MAX_BYTES {
        return Err("voice_recognition_limit".to_owned());
    }
    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(data_len + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm);
    Ok(wav)
}

pub(crate) fn parse_asr_settings_authority(
    value: &Value,
    expected_provider: Option<&str>,
) -> Result<(String, Value), String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "invalid_voice_settings".to_owned())?;
    let provider = obj
        .get("sttProvider")
        .and_then(Value::as_str)
        .filter(|p| matches!(*p, "local" | "openai-compatible" | "volcengine"))
        .ok_or_else(|| "invalid_voice_settings".to_owned())?;
    if let Some(expected) = expected_provider
        && provider != expected
    {
        return Err("settingsChanged".to_owned());
    }
    if provider == "volcengine" && obj.get("configured").and_then(Value::as_bool) != Some(true) {
        return Err("voice_recognition_unavailable".to_owned());
    }
    if provider == "openai-compatible"
        && obj
            .get("sttServerUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err("voice_recognition_unavailable".to_owned());
    }
    let mut snapshot = serde_json::Map::new();
    for key in ASR_AUTHORITY_KEYS {
        snapshot.insert(key.to_owned(), obj.get(key).cloned().unwrap_or(Value::Null));
    }
    Ok((provider.to_owned(), Value::Object(snapshot)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_asr_tickets_and_rejects_expired_or_malformed() {
        let now = 1_700_000_000_000.0;
        let asr = parse_asr_ticket(
            &json!({
                "transport": "volcengine-direct",
                "token": "a.b.c",
                "appId": "app_123",
                "resourceId": "volc.bigasr.sauc.duration",
                "expiresAt": now + 60_000.0,
                "asrContext": "  GCode desktop  ",
            }),
            now,
        )
        .expect("valid asr ticket");
        assert!(
            asr.speech
                .url
                .starts_with("wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async?")
        );
        assert_eq!(asr.context, "GCode desktop");

        // Expired ticket must fail.
        assert!(
            parse_asr_ticket(
                &json!({
                    "transport": "volcengine-direct",
                    "token": "a.b.c",
                    "appId": "app_123",
                    "resourceId": "volc.bigasr.sauc.duration",
                    "expiresAt": now + 1_000.0,
                }),
                now,
            )
            .is_err()
        );
    }

    #[test]
    fn asr_frame_encode_and_decode_partial_and_final() {
        let start = encode_asr_start_frame("术语表").unwrap();
        assert_eq!(&start[0..4], &[0x11, 0x10, 0x10, 0x00]);
        let audio = encode_asr_frame(&[1, 2, 3, 4], true, false);
        assert_eq!(&audio[0..4], &[0x11, 0x20, 0x00, 0x00]);
        let final_audio = encode_asr_frame(&[], true, true);
        assert_eq!(&final_audio[0..4], &[0x11, 0x22, 0x00, 0x00]);

        let body = serde_json::to_vec(&json!({
            "code": 0,
            "result": { "text": "测试转写" }
        }))
        .unwrap();
        // Server response frame: version=1, hdr=1, msg_type=9, flags=2 (final), raw json
        let mut reply = vec![0x11, (9 << 4) | 2, 0x10, 0x00];
        reply.extend_from_slice(&(body.len() as u32).to_be_bytes());
        reply.extend_from_slice(&body);
        let (text, is_final) = decode_asr_frame(&reply).unwrap();
        assert_eq!(text.as_deref(), Some("测试转写"));
        assert!(is_final);
    }

    #[test]
    fn builds_valid_16khz_mono_wav_and_checks_asr_settings_authority() {
        let wav = build_wav_pcm16le(&[0, 1, 2, 3], 16_000).unwrap();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 48);

        let (prov, snap) = parse_asr_settings_authority(
            &json!({
                "sttProvider": "volcengine",
                "configured": true,
                "asrResourceId": "volc.bigasr.sauc.duration",
            }),
            Some("volcengine"),
        )
        .unwrap();
        assert_eq!(prov, "volcengine");
        assert_eq!(
            snap.get("sttProvider").and_then(Value::as_str),
            Some("volcengine")
        );

        // Mismatched provider rejects with settingsChanged
        assert_eq!(
            parse_asr_settings_authority(
                &json!({ "sttProvider": "volcengine", "configured": true }),
                Some("local"),
            )
            .unwrap_err(),
            "settingsChanged"
        );
    }
}
