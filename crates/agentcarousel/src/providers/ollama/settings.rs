//! Only retain numeric generation parameters. Show can also return a template,
//! system prompt, stop strings and local file paths that must stay private.
use super::{canonical_digest, CheckedModel, Error, Pin};
use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_ctx: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_predict: Option<i32>,
}

impl Settings {
    /// AGC must never request an unlimited generation, even when the server
    /// default is unlimited. A caller must supply its own positive token limit.
    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.temperature.is_some_and(|v| !v.is_finite() || v < 0.0)
            || self.num_ctx == Some(0)
            || !matches!(self.num_predict, Some(1..))
            || matches!((self.num_ctx, self.num_predict), (Some(ctx), Some(n)) if i64::from(n) > i64::from(ctx))
        {
            return Err(Error::Settings);
        }
        Ok(())
    }

    fn reported(parameters: &str) -> Result<Self, Error> {
        let mut settings = Self::default();
        for line in parameters.lines() {
            let mut fields = line.split_whitespace();
            let key = fields.next();
            let value = fields.next().unwrap_or_default();
            match key {
                Some("temperature") => {
                    let t: f32 = value.parse().map_err(|_| Error::Invalid)?;
                    if !t.is_finite() || t < 0.0 {
                        return Err(Error::Invalid);
                    }
                    settings.temperature = Some(t);
                }
                Some("seed") => settings.seed = Some(value.parse().map_err(|_| Error::Invalid)?),
                Some("num_ctx") => {
                    settings.num_ctx = Some(value.parse().map_err(|_| Error::Invalid)?)
                }
                Some("num_predict") => {
                    settings.num_predict = Some(value.parse().map_err(|_| Error::Invalid)?)
                }
                _ => continue,
            }
            if fields.next().is_some() {
                return Err(Error::Invalid);
            }
        }
        Ok(settings)
    }
}

#[derive(Deserialize)]
pub(super) struct Show {
    model: Option<String>,
    digest: Option<String>,
    remote_host: Option<String>,
    remote_model: Option<String>,
    capabilities: Vec<String>,
    #[serde(default)]
    parameters: String,
    #[serde(default, deserialize_with = "unique_model_info")]
    model_info: Map<String, Value>,
}

// A plain JSON map would silently replace an earlier architecture or limit.
fn unique_model_info<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Map<String, Value>, D::Error> {
    struct ModelInfo;

    impl<'de> de::Visitor<'de> for ModelInfo {
        type Value = Map<String, Value>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique model metadata keys")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut info = Map::new();
            while let Some((key, value)) = map.next_entry()? {
                if info.insert(key, value).is_some() {
                    return Err(de::Error::custom("duplicate model metadata key"));
                }
            }
            Ok(info)
        }
    }

    deserializer.deserialize_map(ModelInfo)
}

impl Show {
    pub(super) fn check(
        self,
        pin: &Pin,
        options: Settings,
        require_tools: bool,
    ) -> Result<CheckedModel, Error> {
        if self.remote_host.is_some() || self.remote_model.is_some() {
            return Err(Error::Cloud);
        }
        // Show need not echo identity. When supplied, it must match the listing.
        if self.model.is_some_and(|id| id != pin.id)
            || self
                .digest
                .is_some_and(|digest| canonical_digest(digest) != pin.digest)
        {
            return Err(Error::Changed);
        }
        let supports = |name| self.capabilities.iter().any(|c| c == name);
        if !supports("completion") {
            return Err(Error::Completion);
        }
        let tools = supports("tools");
        if require_tools && !tools {
            return Err(Error::Tools);
        }
        let context_limit = match self.model_info.get("general.architecture") {
            None => None,
            Some(Value::String(arch)) => self
                .model_info
                .get(&format!("{arch}.context_length"))
                .map(|v| v.as_u64().filter(|n| *n > 0).ok_or(Error::Invalid))
                .transpose()?,
            Some(_) => return Err(Error::Invalid),
        };
        if context_limit.is_some_and(|limit| {
            options.num_ctx.is_some_and(|n| u64::from(n) > limit)
                || options.num_predict.is_some_and(|n| n as u64 > limit)
        }) {
            return Err(Error::Settings);
        }
        Ok(CheckedModel {
            pin: pin.clone(),
            tools,
            thinking: supports("thinking"),
            context_limit,
            defaults: Settings::reported(&self.parameters)?,
            options,
        })
    }
}
