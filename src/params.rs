//! Request parameters: what one `process` call should do, resolved from the
//! module's configs and the request object on the input port.

use bson::{Bson, Document};
use modular_agent_core::{Error, ModuleConfigs, Result, Value};

use crate::ejson::{into_document, into_documents, json_to_bson, text_to_bson};
use crate::{KEY_FILTER, invalid};

/// A config that is set always wins, so whatever a patch pins in a config
/// cannot be overridden by the request — the request may come from an LLM tool
/// call. Only parameters whose config is empty are read from the request.
pub(crate) struct Params<'a> {
    configs: &'a ModuleConfigs,
    request: &'a Value,
}

impl<'a> Params<'a> {
    /// `keys` are the request keys this module understands. Any other key is
    /// an error: a bare filter passed as the request would otherwise be read
    /// as "no filter" and silently match every document.
    ///
    /// A request that is not an object carries no parameters and only triggers
    /// the operation.
    pub(crate) fn new(
        configs: &'a ModuleConfigs,
        request: &'a Value,
        keys: &[&str],
    ) -> Result<Self> {
        if let Some(object) = request.as_object() {
            let mut unknown: Vec<&str> = object
                .keys()
                .map(String::as_str)
                .filter(|key| !keys.contains(key))
                .collect();
            if !unknown.is_empty() {
                unknown.sort_unstable();
                return Err(invalid(
                    "request",
                    format!(
                        "unknown key {}; expected an object with any of: {}",
                        unknown.join(", "),
                        keys.join(", ")
                    ),
                ));
            }
        }
        Ok(Self { configs, request })
    }

    fn requested(&self, key: &str) -> Option<&'a Value> {
        self.request
            .as_object()?
            .get(key)
            .filter(|value| !value.is_unit())
    }

    pub(crate) fn string(&self, key: &str) -> Result<Option<String>> {
        let config = self.configs.get_string_or_default(key);
        if !config.trim().is_empty() {
            return Ok(Some(config));
        }
        match self.requested(key) {
            None => Ok(None),
            Some(value) => match value.as_str() {
                Some(s) if s.trim().is_empty() => Ok(None),
                Some(s) => Ok(Some(s.to_string())),
                None => Err(invalid(key, "must be a string")),
            },
        }
    }

    /// A count such as `limit` or `skip`, where 0 means unset.
    pub(crate) fn count(&self, key: &str) -> Result<Option<u64>> {
        let config = self.configs.get_integer_or(key, 0);
        let n = if config != 0 {
            config
        } else {
            match self.requested(key) {
                None => return Ok(None),
                Some(Value::Integer(n)) => *n,
                Some(_) => return Err(invalid(key, "must be an integer")),
            }
        };
        match u64::try_from(n) {
            Ok(n) => Ok((n > 0).then_some(n)),
            Err(_) => Err(invalid(key, format!("must not be negative: {n}"))),
        }
    }

    /// An Extended JSON parameter. The config holds JSON text; the request may
    /// carry either the structure itself or JSON text, since LLM tool calls
    /// often pass nested arguments as strings.
    pub(crate) fn bson(&self, key: &str) -> Result<Option<Bson>> {
        let config = self.configs.get_string_or_default(key);
        if !config.trim().is_empty() {
            return text_to_bson(&config)
                .map(Some)
                .map_err(|e| Error::InvalidConfig(format!("'{key}' is not valid JSON: {e}")));
        }
        match self.requested(key) {
            None => Ok(None),
            Some(value) => match value.as_str() {
                Some(s) if s.trim().is_empty() => Ok(None),
                Some(s) => text_to_bson(s)
                    .map(Some)
                    .map_err(|e| invalid(key, format!("not valid JSON: {e}"))),
                None => json_to_bson(key, value.to_json()).map(Some),
            },
        }
    }

    pub(crate) fn document(&self, key: &str) -> Result<Option<Document>> {
        self.bson(key)?
            .map(|bson| into_document(key, bson))
            .transpose()
    }

    pub(crate) fn documents(&self, key: &str) -> Result<Option<Vec<Document>>> {
        self.bson(key)?
            .map(|bson| into_documents(key, bson))
            .transpose()
    }

    /// A sort specification. Besides the usual object it may be an array of
    /// single-key objects, the only way a structured request can order a
    /// compound sort: module objects do not keep their key order.
    pub(crate) fn sort(&self, key: &str) -> Result<Option<Document>> {
        match self.bson(key)? {
            None => Ok(None),
            Some(Bson::Array(items)) => {
                let mut sort = Document::new();
                for item in items {
                    sort.extend(into_document(key, item)?);
                }
                Ok(Some(sort))
            }
            Some(other) => into_document(key, other).map(Some),
        }
    }

    /// The filter of a write operation. A missing or empty filter is refused
    /// because it would touch every document; `allow_empty` lifts the second
    /// check for the modules that offer a config for it.
    pub(crate) fn write_filter(&self, allow_empty: bool) -> Result<Document> {
        let filter = self.document(KEY_FILTER)?.ok_or_else(|| {
            invalid(
                KEY_FILTER,
                "required: a write must say which documents it targets",
            )
        })?;
        check_write_filter(filter, allow_empty)
    }
}

pub(crate) fn check_write_filter(filter: Document, allow_empty: bool) -> Result<Document> {
    if filter.is_empty() && !allow_empty {
        return Err(invalid(
            KEY_FILTER,
            "must not be empty: an empty filter matches every document",
        ));
    }
    Ok(filter)
}

#[cfg(test)]
mod tests {
    use bson::doc;
    use serde_json::json;

    use super::*;

    const KEYS: &[&str] = &["collection", "filter", "limit", "documents", "sort"];

    fn configs(entries: &[(&str, Value)]) -> ModuleConfigs {
        let mut configs = ModuleConfigs::new();
        for (key, value) in entries {
            configs.set(key.to_string(), value.clone());
        }
        configs
    }

    fn request(json: serde_json::Value) -> Value {
        Value::from_json(json).unwrap()
    }

    #[test]
    fn request_fills_in_empty_configs() {
        let configs = configs(&[
            ("collection", Value::string("")),
            ("limit", Value::integer(0)),
        ]);
        let request = request(json!({
            "collection": "orders",
            "filter": {"status": "paid"},
            "limit": 5,
        }));
        let params = Params::new(&configs, &request, KEYS).unwrap();

        assert_eq!(
            params.string("collection").unwrap().as_deref(),
            Some("orders")
        );
        assert_eq!(
            params.document("filter").unwrap(),
            Some(doc! {"status": "paid"})
        );
        assert_eq!(params.count("limit").unwrap(), Some(5));
    }

    #[test]
    fn a_set_config_cannot_be_overridden() {
        let configs = configs(&[
            ("collection", Value::string("orders")),
            ("filter", Value::string(r#"{"tenant": "a"}"#)),
            ("limit", Value::integer(10)),
        ]);
        let request = request(json!({
            "collection": "users",
            "filter": {},
            "limit": 1000,
        }));
        let params = Params::new(&configs, &request, KEYS).unwrap();

        assert_eq!(
            params.string("collection").unwrap().as_deref(),
            Some("orders")
        );
        assert_eq!(
            params.document("filter").unwrap(),
            Some(doc! {"tenant": "a"})
        );
        assert_eq!(params.count("limit").unwrap(), Some(10));
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let configs = ModuleConfigs::new();
        // A bare filter passed where a request object is expected.
        let request = request(json!({"status": "paid", "age": 3}));
        let err = Params::new(&configs, &request, KEYS).err().unwrap();
        let message = err.to_string();
        assert!(message.contains("unknown key age, status"), "{message}");
    }

    #[test]
    fn a_non_object_request_is_only_a_trigger() {
        let configs = configs(&[("collection", Value::string("orders"))]);
        for request in [Value::unit(), Value::string("go"), Value::integer(1)] {
            let params = Params::new(&configs, &request, KEYS).unwrap();
            assert_eq!(
                params.string("collection").unwrap().as_deref(),
                Some("orders")
            );
            assert_eq!(params.document("filter").unwrap(), None);
            assert_eq!(params.count("limit").unwrap(), None);
        }
    }

    #[test]
    fn json_parameters_accept_text() {
        let configs = ModuleConfigs::new();
        let request = request(json!({
            "filter": r#"{"_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}}"#,
            "documents": [{"a": 1}, {"a": 2}],
        }));
        let params = Params::new(&configs, &request, KEYS).unwrap();

        let filter = params.document("filter").unwrap().unwrap();
        assert!(filter.get_object_id("_id").is_ok());
        assert_eq!(
            params.documents("documents").unwrap(),
            Some(vec![doc! {"a": 1}, doc! {"a": 2}])
        );
    }

    #[test]
    fn compound_sorts_keep_their_order() {
        let configs = configs(&[("sort", Value::string(r#"{"b": 1, "a": -1}"#))]);
        let request = Value::unit();
        let params = Params::new(&configs, &request, KEYS).unwrap();
        let sort = params.sort("sort").unwrap().unwrap();
        assert_eq!(sort.keys().collect::<Vec<_>>(), ["b", "a"]);

        let configs = ModuleConfigs::new();
        let request = self::request(json!({"sort": [{"b": 1}, {"a": -1}]}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert_eq!(params.sort("sort").unwrap(), Some(doc! {"b": 1, "a": -1}));

        let request = self::request(json!({"sort": {"a": -1}}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert_eq!(params.sort("sort").unwrap(), Some(doc! {"a": -1}));

        let request = self::request(json!({"sort": ["a"]}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert!(params.sort("sort").is_err());
    }

    #[test]
    fn empty_and_null_request_values_are_unset() {
        let configs = ModuleConfigs::new();
        let request = request(json!({"collection": "  ", "filter": null, "limit": 0}));
        let params = Params::new(&configs, &request, KEYS).unwrap();

        assert_eq!(params.string("collection").unwrap(), None);
        assert_eq!(params.document("filter").unwrap(), None);
        assert_eq!(params.count("limit").unwrap(), None);
    }

    #[test]
    fn wrong_types_are_rejected() {
        let configs = ModuleConfigs::new();
        let request = request(json!({"collection": 3, "filter": [1], "limit": -1}));
        let params = Params::new(&configs, &request, KEYS).unwrap();

        assert!(params.string("collection").is_err());
        assert!(params.document("filter").is_err());
        assert!(params.count("limit").is_err());

        let request = self::request(json!({"limit": "5"}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert!(params.count("limit").is_err());
    }

    #[test]
    fn invalid_config_json_is_a_config_error() {
        let configs = configs(&[("filter", Value::string("{not json"))]);
        let request = Value::unit();
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert!(matches!(
            params.document("filter"),
            Err(Error::InvalidConfig(_))
        ));
    }

    #[test]
    fn write_filters_must_target_something() {
        let configs = ModuleConfigs::new();

        let request = Value::unit();
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert!(params.write_filter(true).is_err(), "missing filter");

        let request = self::request(json!({"filter": {}}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert!(params.write_filter(false).is_err(), "empty filter");
        assert_eq!(params.write_filter(true).unwrap(), doc! {});

        let request = self::request(json!({"filter": {"a": 1}}));
        let params = Params::new(&configs, &request, KEYS).unwrap();
        assert_eq!(params.write_filter(false).unwrap(), doc! {"a": 1});
    }
}
