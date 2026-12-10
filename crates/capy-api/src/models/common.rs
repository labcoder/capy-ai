//! Shared primitives, lenient float serde, and model/target options.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

/// Deserializes `null` as `T::default()` when paired with `#[serde(default)]`.
pub(crate) fn default_on_null<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// Lenient `f64` serde supporting JSON numbers and `"Infinity"` / `"-Infinity"` / `"NaN"`.
pub mod lenient_f64 {
    use std::fmt;

    use serde::de::{self, Deserializer, Visitor};
    use serde::ser::Serializer;

    struct LenientF64Visitor;

    impl Visitor<'_> for LenientF64Visitor {
        type Value = f64;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON number or \"Infinity\" / \"-Infinity\" / \"NaN\"")
        }

        fn visit_f64<E: de::Error>(self, value: f64) -> Result<f64, E> {
            Ok(value)
        }

        #[allow(clippy::cast_precision_loss)]
        fn visit_i64<E: de::Error>(self, value: i64) -> Result<f64, E> {
            Ok(value as f64)
        }

        #[allow(clippy::cast_precision_loss)]
        fn visit_u64<E: de::Error>(self, value: u64) -> Result<f64, E> {
            Ok(value as f64)
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<f64, E> {
            match value {
                "Infinity" => Ok(f64::INFINITY),
                "-Infinity" => Ok(f64::NEG_INFINITY),
                "NaN" => Ok(f64::NAN),
                other => other
                    .parse::<f64>()
                    .map_err(|_| E::custom(format!("invalid float string `{other}`"))),
            }
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        deserializer.deserialize_any(LenientF64Visitor)
    }

    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        if value.is_nan() {
            serializer.serialize_str("NaN")
        } else if value.is_infinite() {
            if value.is_sign_positive() {
                serializer.serialize_str("Infinity")
            } else {
                serializer.serialize_str("-Infinity")
            }
        } else {
            serializer.serialize_f64(*value)
        }
    }
}

/// Lenient `Option<f64>` serde supporting `null`, numbers, and special float strings.
pub mod lenient_opt_f64 {
    use std::fmt;

    use serde::de::{Deserializer, Visitor};
    use serde::ser::Serializer;

    struct OptLenientF64Visitor;

    impl<'de> Visitor<'de> for OptLenientF64Visitor {
        type Value = Option<f64>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("null, a JSON number, or \"Infinity\" / \"-Infinity\" / \"NaN\"")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            super::lenient_f64::deserialize(deserializer).map(Some)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<f64>, D::Error> {
        deserializer.deserialize_option(OptLenientF64Visitor)
    }

    #[allow(clippy::ref_option)]
    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => super::lenient_f64::serialize(v, serializer),
            None => serializer.serialize_none(),
        }
    }
}

/// Visibility scope of a project or thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Visible to everyone in the organization.
    Org,
    /// Visible only to its owner and explicitly shared members.
    Private,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Machine size tier for cloud thread execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineSize {
    Small,
    Medium,
    Large,
    Ultra,
    Hyper,
    Bigguy,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// GitHub pull request author policy for a thread or message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestAuthor {
    /// Acting human's GitHub account.
    User,
    /// Capy GitHub App bot.
    Capy,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Reasoning effort mode for `ModelSelection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningMode {
    None,
    Instant,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Optional boolean mode flags on `ModelSelection`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelModes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pro: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultrafast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daybreak: Option<bool>,
}

/// Model selection payload for thread creation, Captain creation, or messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelection {
    /// Canonical model identifier.
    pub model_id: String,
    /// Optional reasoning depth override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_mode: Option<ReasoningMode>,
    /// Optional model mode toggles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<ModelModes>,
}

impl ModelSelection {
    /// Creates a `ModelSelection` for a given `model_id`.
    pub fn new(model_id: impl Into<String>) -> Self {
        Self {
            model_id: model_id.into(),
            reasoning_mode: None,
            modes: None,
        }
    }
}

/// Source in the model-default chain that supplied or skipped a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelDefaultSource {
    Personal,
    ServiceUser,
    Slack,
    Linear,
    Org,
    Platform,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// An earlier default in the chain that could not run when a message was admitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDefaultSkip {
    pub model_id: String,
    pub source: ModelDefaultSource,
    pub reason: String,
}

/// Resolved default model metadata returned when a caller omitted `model`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultedModel {
    pub model_id: String,
    pub source: ModelDefaultSource,
    #[serde(default, deserialize_with = "default_on_null")]
    pub skipped: Vec<ModelDefaultSkip>,
}

/// Paired device placement target for creating a thread on a user's machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTarget {
    /// Target paired device identifier.
    pub device_id: String,
    /// Workspace layout on the device.
    pub workspace: DeviceWorkspace,
}

/// Workspace checkout mode on a paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeviceWorkspace {
    /// Run directly inside an existing linked folder.
    Linked {
        root: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roots: Option<BTreeMap<String, String>>,
    },
    /// Create a fresh git worktree on the device.
    Worktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<BTreeMap<String, String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repos: Option<Vec<String>>,
        #[serde(
            default,
            rename = "startFromOrigin",
            skip_serializing_if = "Option::is_none"
        )]
        start_from_origin: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<String>,
    },
}
