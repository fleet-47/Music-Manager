//! Serde helpers shared by the types that are saved as TOML.

/// A `Option<Duration>` stored as whole seconds (TOML has no duration type). Sub-second parts are
/// dropped, which is harmless: matching tolerates 3 s.
pub(crate) mod opt_secs {
    use std::borrow::Borrow;
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer, T: Borrow<Option<Duration>>>(
        value: &T,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value.borrow() {
            Some(duration) => serializer.serialize_u64(duration.as_secs()),
            None => serializer.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Duration>, D::Error> {
        Ok(Option::<u64>::deserialize(deserializer)?.map(Duration::from_secs))
    }
}
