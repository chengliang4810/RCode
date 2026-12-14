use crate::relay_crypto::{self as crypto, FrameDecryptor, FrameEncryptor, Jwk};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

pub struct Identity {
    signer: EcdsaKeyPair,
    private: Jwk,
    public: Jwk,
    server_id: String,
    pk: String,
}
fn failed<T>(_: T) -> io::Error {
    io::Error::other("relay identity unavailable")
}
impl Identity {
    pub fn open(root: &Path) -> io::Result<Self> {
        let rng = SystemRandom::new();
        let stored = gcode_ai::settings::relay_identity(root, || {
            let signing = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                .map_err(failed)?;
            let encryption = crypto::generate_keypair().map_err(failed)?;
            serde_json::to_vec(&(B64.encode(signing.as_ref()), encryption.private_jwk))
                .map_err(failed)
        })?;
        let (encoded, private): (String, Jwk) = serde_json::from_slice(&stored).map_err(failed)?;
        let public = crypto::export_public_jwk(
            &crypto::import_private_jwk(&private)
                .map_err(failed)?
                .public_key(),
        );
        let signer = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &B64.decode(encoded).map_err(failed)?,
            &rng,
        )
        .map_err(failed)?;
        let bytes = signer.public_key().as_ref();
        let jwk = format!(
            r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
            B64.encode(&bytes[1..33]),
            B64.encode(&bytes[33..])
        );
        Ok(Self {
            signer,
            private,
            public,
            server_id: B64.encode(Sha256::digest(jwk.as_bytes())),
            pk: B64.encode(jwk),
        })
    }
    pub fn candidate(&self, url: &Url) -> Value {
        json!({"type":"relay","relayUrl":url.as_str(),"serverId":self.server_id,"hostEncPubJwk":self.public,"priority":30})
    }
    pub fn signed(&self, url: &Url, connection: Option<&str>) -> io::Result<String> {
        let role = if connection.is_some() {
            "host-data"
        } else {
            "host-control"
        };
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(failed)?
            .as_millis();
        let msg = format!(
            "{ts}.{}.{role}.{}",
            self.server_id,
            connection.unwrap_or_default()
        );
        let sig = self
            .signer
            .sign(&SystemRandom::new(), msg.as_bytes())
            .map_err(failed)?;
        let mut url = url.clone();
        url.query_pairs_mut()
            .append_pair("v", "1")
            .append_pair("role", role)
            .append_pair("serverId", &self.server_id)
            .append_pair("ts", &ts.to_string())
            .append_pair("sig", &B64.encode(sig.as_ref()))
            .append_pair("pk", &self.pk);
        if let Some(id) = connection {
            url.query_pairs_mut().append_pair("connectionId", id);
        }
        Ok(url.to_string())
    }
    pub fn handshake(&self, v: &Value) -> io::Result<(FrameEncryptor, FrameDecryptor)> {
        if v["t"] != "hello" || v["v"] != 1 {
            return Err(failed(()));
        }
        let peer: Jwk = serde_json::from_value(v["clientPubJwk"].clone()).map_err(failed)?;
        if peer.d.is_some() {
            return Err(failed(()));
        }
        let nonce = B64
            .decode(v["nonce"].as_str().unwrap_or_default())
            .map_err(failed)?;
        let keys = crypto::derive_session_keys(&self.private, &peer, &nonce).map_err(failed)?;
        Ok((
            FrameEncryptor::new(&keys.host_to_client).map_err(failed)?,
            FrameDecryptor::new(&keys.client_to_host).map_err(failed)?,
        ))
    }
}
