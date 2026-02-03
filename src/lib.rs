#![recursion_limit = "256"]

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use bson::{Bson, Document};
use futures_util::StreamExt;
use im::{HashMap, hashmap};
use modular_agent_core::{Agent, AgentError, AgentValue};
use mongodb::{Client, Collection, Cursor};

mod aggregate;
mod count;
mod delete;
mod find;
mod insert;
mod update;

pub use aggregate::*;
pub use count::*;
pub use delete::*;
pub use find::*;
pub use insert::*;
pub use update::*;

// ============================================================================
// Constants
// ============================================================================

pub(crate) static CATEGORY: &str = "DB/MongoDB";

pub(crate) static PORT_VALUE: &str = "value";
pub(crate) static PORT_ARRAY: &str = "array";
pub(crate) static PORT_OBJECT: &str = "object";

pub(crate) static CONFIG_CONNECTION: &str = "connection";
pub(crate) static CONFIG_DATABASE: &str = "database";
pub(crate) static CONFIG_COLLECTION: &str = "collection";
pub(crate) static CONFIG_FILTER: &str = "filter";

// ============================================================================
// Connection Management
// ============================================================================

static CLIENT_MAP: OnceLock<Mutex<BTreeMap<String, Client>>> = OnceLock::new();

pub(crate) async fn get_client(connection_string: &str) -> Result<Client, AgentError> {
    let client_map = CLIENT_MAP.get_or_init(|| Mutex::new(BTreeMap::new()));

    if let Some(client) = client_map.lock().unwrap().get(connection_string).cloned() {
        return Ok(client);
    }

    let client = Client::with_uri_str(connection_string)
        .await
        .map_err(|e| AgentError::IoError(format!("MongoDB connection error: {}", e)))?;

    let mut map_guard = client_map.lock().unwrap();
    let entry = map_guard
        .entry(connection_string.to_string())
        .or_insert_with(|| client.clone());
    Ok(entry.clone())
}

/// Normalize connection string to MongoDB URI format.
/// - Empty string -> `mongodb://localhost:27017`
/// - `mongodb://...` or `mongodb+srv://...` -> as-is
/// - `host:port` -> `mongodb://host:port`
/// - `host` -> `mongodb://host:27017`
pub(crate) fn normalize_connection_string(db: &str) -> String {
    if db.is_empty() {
        return "mongodb://localhost:27017".to_string();
    }

    if db.starts_with("mongodb://") || db.starts_with("mongodb+srv://") {
        return db.to_string();
    }

    if db.contains(':') && !db.contains("://") {
        return format!("mongodb://{}", db);
    }

    format!("mongodb://{}:27017", db)
}

// ============================================================================
// Type Conversion: AgentValue <-> BSON
// ============================================================================

pub(crate) fn agent_value_to_bson(value: &AgentValue) -> Result<Bson, AgentError> {
    match value {
        AgentValue::Unit => Ok(Bson::Null),
        AgentValue::Boolean(b) => Ok(Bson::Boolean(*b)),
        AgentValue::Integer(i) => Ok(Bson::Int64(*i)),
        AgentValue::Number(n) => Ok(Bson::Double(*n)),
        AgentValue::String(s) => Ok(Bson::String(s.as_ref().clone())),
        AgentValue::Array(arr) => {
            let bson_arr: Result<Vec<Bson>, AgentError> =
                arr.iter().map(agent_value_to_bson).collect();
            Ok(Bson::Array(bson_arr?))
        }
        AgentValue::Object(obj) => {
            let mut doc = Document::new();
            for (k, v) in obj.iter() {
                doc.insert(k.clone(), agent_value_to_bson(v)?);
            }
            Ok(Bson::Document(doc))
        }
        AgentValue::Tensor(t) => {
            let arr: Vec<Bson> = t.iter().map(|&v| Bson::Double(v as f64)).collect();
            Ok(Bson::Array(arr))
        }
        AgentValue::Message(_) | AgentValue::Error(_) => {
            let json = serde_json::to_string(&value.to_json()).unwrap_or_default();
            Ok(Bson::String(json))
        }
        #[cfg(feature = "image")]
        AgentValue::Image(_) => {
            let json = serde_json::to_string(&value.to_json()).unwrap_or_default();
            Ok(Bson::String(json))
        }
    }
}

pub(crate) fn bson_to_agent_value(bson: &Bson) -> AgentValue {
    match bson {
        Bson::Null => AgentValue::unit(),
        Bson::Boolean(b) => AgentValue::boolean(*b),
        Bson::Int32(i) => AgentValue::integer(*i as i64),
        Bson::Int64(i) => AgentValue::integer(*i),
        Bson::Double(d) => AgentValue::number(*d),
        Bson::String(s) => AgentValue::string(s.clone()),
        Bson::Array(arr) => {
            let values: im::Vector<AgentValue> = arr.iter().map(bson_to_agent_value).collect();
            AgentValue::array(values)
        }
        Bson::Document(doc) => document_to_agent_value(doc),
        Bson::ObjectId(oid) => AgentValue::string(oid.to_hex()),
        Bson::DateTime(dt) => AgentValue::integer(dt.timestamp_millis()),
        Bson::Timestamp(ts) => AgentValue::object(hashmap! {
            "time".into() => AgentValue::integer(ts.time as i64),
            "increment".into() => AgentValue::integer(ts.increment as i64),
        }),
        Bson::Binary(bin) => {
            let arr: im::Vector<AgentValue> = bin
                .bytes
                .iter()
                .map(|&b| AgentValue::integer(b as i64))
                .collect();
            AgentValue::array(arr)
        }
        Bson::Decimal128(d) => AgentValue::string(d.to_string()),
        Bson::RegularExpression(re) => AgentValue::object(hashmap! {
            "pattern".into() => AgentValue::string(re.pattern.clone()),
            "options".into() => AgentValue::string(re.options.clone()),
        }),
        Bson::Symbol(s) => AgentValue::string(s.to_string()),
        Bson::JavaScriptCode(code) => AgentValue::string(code.clone()),
        Bson::JavaScriptCodeWithScope(code) => AgentValue::object(hashmap! {
            "code".into() => AgentValue::string(code.code.clone()),
            "scope".into() => bson_to_agent_value(&Bson::Document(code.scope.clone())),
        }),
        Bson::Undefined => AgentValue::unit(),
        Bson::MinKey | Bson::MaxKey => AgentValue::unit(),
        Bson::DbPointer(_) => AgentValue::unit(),
    }
}

pub(crate) fn agent_value_to_document(value: &AgentValue) -> Result<Document, AgentError> {
    match agent_value_to_bson(value)? {
        Bson::Document(doc) => Ok(doc),
        other => {
            let mut doc = Document::new();
            doc.insert("value", other);
            Ok(doc)
        }
    }
}

pub(crate) fn document_to_agent_value(doc: &Document) -> AgentValue {
    let mut map: HashMap<String, AgentValue> = HashMap::new();
    for (k, v) in doc.iter() {
        map.insert(k.clone(), bson_to_agent_value(v));
    }
    AgentValue::object(map)
}

// ============================================================================
// Helper Functions
// ============================================================================

/// Get MongoDB collection from agent configs
pub(crate) async fn get_collection_from_config<T: Agent>(
    agent: &T,
) -> Result<Collection<Document>, AgentError> {
    let config = agent.configs()?;
    let connection = normalize_connection_string(&config.get_string_or_default(CONFIG_CONNECTION));
    let client = get_client(&connection).await?;

    let database = config.get_string(CONFIG_DATABASE)?;
    if database.trim().is_empty() {
        return Err(AgentError::InvalidValue(
            "'database' config is required".into(),
        ));
    }

    let collection_name = config.get_string(CONFIG_COLLECTION)?;
    if collection_name.trim().is_empty() {
        return Err(AgentError::InvalidValue(
            "'collection' config is required".into(),
        ));
    }

    Ok(client
        .database(&database)
        .collection::<Document>(&collection_name))
}

/// Build filter from config text or input value
/// - If config has non-empty filter JSON, use it
/// - Otherwise, if input value is not Unit, convert it to document
/// - Otherwise, return empty document (match all)
pub(crate) fn build_filter<T: Agent>(
    agent: &T,
    value: &AgentValue,
    config_key: &str,
) -> Result<Document, AgentError> {
    let config = agent.configs()?;
    let filter_json = config.get_string_or_default(config_key);

    if !filter_json.trim().is_empty() {
        return serde_json::from_str(&filter_json)
            .map_err(|e| AgentError::InvalidValue(format!("Invalid filter JSON: {}", e)));
    }

    if !matches!(value, AgentValue::Unit) {
        return agent_value_to_document(value);
    }

    Ok(Document::new())
}

/// Collect all documents from a cursor
pub(crate) async fn collect_cursor(
    cursor: &mut Cursor<Document>,
) -> Result<Vec<Document>, AgentError> {
    let mut docs = Vec::new();
    while let Some(result) = cursor.next().await {
        let doc =
            result.map_err(|e| AgentError::IoError(format!("MongoDB cursor error: {}", e)))?;
        docs.push(doc);
    }
    Ok(docs)
}

/// Parse optional JSON text config to Document
pub(crate) fn parse_optional_document<T: Agent>(
    agent: &T,
    key: &str,
) -> Result<Option<Document>, AgentError> {
    let config = agent.configs()?;
    let json = config.get_string_or_default(key);

    if json.trim().is_empty() {
        return Ok(None);
    }

    serde_json::from_str(&json)
        .map(Some)
        .map_err(|e| AgentError::InvalidValue(format!("Invalid {} JSON: {}", key, e)))
}

/// Convert Vec<Document> to AgentValue array
pub(crate) fn documents_to_array(docs: Vec<Document>) -> AgentValue {
    let values: im::Vector<AgentValue> = docs.iter().map(document_to_agent_value).collect();
    AgentValue::array(values)
}
