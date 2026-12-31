//! Native Ollama preflight. Only the model pin and generation options belong in
//! project configuration. The caller supplies the server separately for each run.
use crate::core::tls::{self, Policy};
use crate::runtime::observations::ModelIdentity;
use reqwest::{redirect, Client, StatusCode, Url};
use serde::{
    de::{self, DeserializeOwned},
    Deserialize, Deserializer, Serialize,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    net::IpAddr,
    time::Duration,
};
use thiserror::Error;

mod settings;
pub(crate) use settings::Settings;
use settings::Show;

#[cfg(test)]
mod tests;

const CATALOG_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("use a local Ollama server URL without credentials, query or fragment")]
    Endpoint,
    #[error("invalid Ollama timeout or generation settings")]
    Settings,
    #[error("Ollama request timed out")]
    Timeout,
    #[error("Ollama request failed")]
    Transport,
    #[error("Ollama returned HTTP status {0}")]
    Status(u16),
    #[error("Ollama response exceeds the size limit")]
    TooLarge,
    #[error("invalid Ollama response")]
    Invalid,
    #[error("Ollama reported an error")]
    Provider,
    #[error("select an exact installed Ollama model and SHA-256 digest")]
    Pin,
    #[error("remote Ollama models are unsupported")]
    Cloud,
    #[error("selected Ollama model is not installed")]
    Missing,
    #[error("installed Ollama model digest changed")]
    Changed,
    #[error("Ollama model lacks completion support")]
    Completion,
    #[error("Ollama model lacks tool support")]
    Tools,
}

fn transport(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}

// Accept explicit private addresses without resolving arbitrary DNS names.
pub(crate) fn local_host(url: &Url) -> bool {
    match url.host_str().unwrap_or_default() {
        "localhost" => true,
        host => match host.trim_matches(['[', ']']).parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
            Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
            Err(_) => false,
        },
    }
}

// The legacy profile can supply a generate or chat URL for the same server.
fn local_server(raw: &str) -> Result<Url, Error> {
    let url = Url::parse(raw).map_err(|_| Error::Endpoint)?;
    if !local_host(&url)
        || !matches!(url.scheme(), "http" | "https")
        || raw.contains(['@', '\\'])
        || raw.chars().any(char::is_whitespace)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(
            url.path().trim_end_matches('/'),
            "" | "/api/generate" | "/api/chat"
        )
    {
        return Err(Error::Endpoint);
    }
    Ok(url)
}

/// No Debug or serialization for the private connection.
pub(crate) struct Ollama {
    server: Url,
    client: Client,
}

/// Save both fields from the selected listing. Never infer a tag or repin on drift.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pin {
    pub id: String,
    pub digest: String,
}

impl Pin {
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if cloud_name(&self.id) {
            return Err(Error::Cloud);
        }
        let (name, tag) = self.id.rsplit_once(':').ok_or(Error::Pin)?;
        let valid = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_alphanumeric())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if self.id.len() > 256
            || !valid(tag)
            || !name.split('/').all(valid)
            || is_authority(name, tag)
            || !self.digest.strip_prefix("sha256:").is_some_and(|hex| {
                hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
        {
            return Err(Error::Pin);
        }
        Ok(())
    }
}

// A server can echo its host anywhere in a model path. Normalize IPv4
// aliases as we do when opening the connection. Numeric tags are valid.
fn is_authority(name: &str, tag: &str) -> bool {
    let bare_port = !name.contains('/') && tag.bytes().all(|b| b.is_ascii_digit());
    name.split('/').any(|part| {
        Url::parse(&format!("http://{part}")).is_ok_and(|url| {
            local_host(&url)
                || url.domain() == Some("localhost.")
                || (bare_port && url.domain().is_none())
        })
    })
}

fn canonical_digest(digest: String) -> String {
    if digest.starts_with("sha256:") {
        digest
    } else {
        format!("sha256:{digest}")
    }
}

pub(crate) fn cloud_name(id: &str) -> bool {
    id.to_ascii_lowercase().contains("cloud")
}

#[derive(Deserialize)]
struct Tags {
    models: Vec<TagObject>,
}

// Derived struct deserializers also accept positional arrays. Require a map
// and pass its entries directly to Tag so duplicate fields remain visible.
struct TagObject(Tag);

impl<'de> Deserialize<'de> for TagObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TagVisitor;

        impl<'de> de::Visitor<'de> for TagVisitor {
            type Value = TagObject;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an Ollama model object")
            }

            fn visit_map<M: de::MapAccess<'de>>(self, map: M) -> Result<TagObject, M::Error> {
                Tag::deserialize(de::value::MapAccessDeserializer::new(map)).map(TagObject)
            }
        }

        deserializer.deserialize_map(TagVisitor)
    }
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    model: Option<String>,
    digest: String,
    remote_host: Option<String>,
    remote_model: Option<String>,
}

/// The server reports capabilities and defaults. Neither proves that the model
/// will use a tool or that any particular generation setting took effect.
#[derive(Debug)]
pub(crate) struct CheckedModel {
    pub pin: Pin,
    pub tools: bool,
    pub thinking: bool,
    pub context_limit: Option<u64>,
    pub defaults: Settings,
    pub options: Settings,
}

impl CheckedModel {
    pub(crate) fn identity(&self) -> ModelIdentity {
        ModelIdentity::Known {
            provider: "ollama".into(),
            model: self.pin.id.clone(),
            digest: self.pin.digest.clone(),
        }
    }
}

impl Ollama {
    pub(crate) fn new(endpoint: &str, timeout: Duration) -> Result<Self, Error> {
        let server = local_server(endpoint)?;
        if timeout.is_zero() || timeout > Duration::from_secs(3600) {
            return Err(Error::Settings);
        }
        let client = tls::client_builder(Policy::RequirePq)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()
            .map_err(transport)?;
        Ok(Self { server, client })
    }

    async fn request<T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<Value>,
        limit: usize,
    ) -> Result<T, Error> {
        let bytes = self.request_bytes(path, body, limit).await?;
        serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)
    }

    async fn request_bytes(
        &self,
        path: &str,
        body: Option<Value>,
        limit: usize,
    ) -> Result<Vec<u8>, Error> {
        let mut url = self.server.clone();
        url.set_path(path);
        let request = match body {
            Some(body) => self.client.post(url).json(&body),
            None => self.client.get(url),
        };
        let mut response = request.send().await.map_err(transport)?;
        if response.status() != StatusCode::OK {
            return Err(Error::Status(response.status().as_u16()));
        }
        if response.content_length().is_some_and(|n| n > limit as u64) {
            return Err(Error::TooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if chunk.len() > limit - bytes.len() {
                return Err(Error::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        // Require a JSON object. Error fields override any apparent success.
        // Decode the original bytes again so duplicate typed fields fail.
        let fields: BTreeMap<String, serde::de::IgnoredAny> =
            serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        if fields.contains_key("error") {
            return Err(Error::Provider);
        }
        Ok(bytes)
    }

    /// Preserve server order. Cloud entries cannot be selected, even under a
    /// local-looking alias. An ambiguous listing cannot establish identity.
    pub(crate) async fn installed(&self) -> Result<Vec<Pin>, Error> {
        let tags: Tags = self.request("/api/tags", None, CATALOG_LIMIT).await?;
        let mut ids = HashSet::new();
        let mut pins = Vec::new();
        for TagObject(tag) in tags.models {
            if !ids.insert(tag.name.clone()) || tag.model.as_ref().is_some_and(|m| m != &tag.name) {
                return Err(Error::Invalid);
            }
            if cloud_name(&tag.name) || tag.remote_host.is_some() || tag.remote_model.is_some() {
                continue;
            }
            let pin = Pin {
                id: tag.name,
                digest: canonical_digest(tag.digest),
            };
            pin.validate().map_err(|_| Error::Invalid)?;
            pins.push(pin);
        }
        Ok(pins)
    }

    pub(crate) async fn verify_pin(&self, expected: &Pin) -> Result<(), Error> {
        expected.validate()?;
        let actual = self
            .installed()
            .await?
            .into_iter()
            .find(|pin| pin.id == expected.id)
            .ok_or(Error::Missing)?;
        if actual.digest != expected.digest {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// An exclusive client checks device residency before inference. Scheduling
    /// remains the caller's responsibility across processes.
    pub(crate) async fn check_resident(&self, pin: &Pin) -> Result<(), Error> {
        let active: Tags = self.request("/api/ps", None, CATALOG_LIMIT).await?;
        if active.models.len() > 1
            || active.models.into_iter().any(|TagObject(m)| {
                m.name != pin.id
                    || canonical_digest(m.digest) != pin.digest
                    || m.model.is_some_and(|s| s != pin.id)
                    || m.remote_host.is_some()
                    || m.remote_model.is_some()
            })
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// Show is keyed by a mutable tag. Check both sides of the inspection.
    pub(crate) async fn inspect(
        &self,
        pin: &Pin,
        options: Settings,
        require_tools: bool,
    ) -> Result<CheckedModel, Error> {
        options.validate()?;
        self.verify_pin(pin).await?;
        let show: Show = self
            .request("/api/show", Some(json!({"model": pin.id})), CATALOG_LIMIT)
            .await?;
        let checked = show.check(pin, options, require_tools)?;
        self.verify_pin(pin).await?;
        Ok(checked)
    }
}

pub(crate) mod chat;
