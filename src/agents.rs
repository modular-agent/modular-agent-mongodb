use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use bson::{Bson, Document, doc};
use futures_util::StreamExt;
use im::{HashMap, Vector, hashmap};
use modular_agent_core::{
    Agent, AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent,
    ModularAgent, async_trait, modular_agent,
};
use mongodb::Client;
use mongodb::options::{FindOneOptions, FindOptions, UpdateOptions};
use serde::{Deserialize, Serialize};

static CLIENT_MAP: OnceLock<Mutex<BTreeMap<String, Client>>> = OnceLock::new();

static CATEGORY: &str = "DB/MongoDB";

static PORT_ARRAY: &str = "array";
static PORT_VALUE: &str = "value";
static PORT_TABLE: &str = "table";

static CONFIG_DB: &str = "db";
static CONFIG_SCRIPT: &str = "script";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MongoScript {
    pub database: String,
    pub collection: String,
    pub operation: String,
    #[serde(default)]
    pub filter: Option<Document>,
    #[serde(default)]
    pub document: Option<Document>,
    #[serde(default)]
    pub documents: Option<Vec<Document>>,
    #[serde(default)]
    pub update: Option<Document>,
    #[serde(default)]
    pub pipeline: Option<Vec<Document>>,
    #[serde(default)]
    pub options: Option<MongoOptions>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MongoOptions {
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub skip: Option<u64>,
    #[serde(default)]
    pub sort: Option<Document>,
    #[serde(default)]
    pub projection: Option<Document>,
    #[serde(default)]
    pub upsert: Option<bool>,
}

#[modular_agent(
    title = "MongoDB Script",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_TABLE],
    string_config(name = CONFIG_DB),
    text_config(name = CONFIG_SCRIPT)
)]
struct MongoDbScriptAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbScriptAgent {
    fn new(ma: ModularAgent, id: String, spec: AgentSpec) -> Result<Self, AgentError> {
        Ok(Self {
            data: AgentData::new(ma, id, spec),
        })
    }

    async fn process(
        &mut self,
        ctx: AgentContext,
        _port: String,
        value: AgentValue,
    ) -> Result<(), AgentError> {
        let config = self.configs()?;
        let script_json = config.get_string(CONFIG_SCRIPT)?;
        if script_json.is_empty() {
            return Ok(());
        }

        let connection_string =
            normalize_connection_string(&config.get_string_or_default(CONFIG_DB));
        let client = get_client(&connection_string).await?;

        let mut script: MongoScript = serde_json::from_str(&script_json)
            .map_err(|e| AgentError::InvalidValue(format!("Invalid script JSON: {}", e)))?;

        // Merge input value into filter or document if not specified
        merge_input_value(&mut script, &value)?;

        let result = execute_mongo_operation(&client, &script).await?;
        let output_value = documents_to_table(result);

        self.output(ctx, PORT_TABLE, output_value).await
    }
}

async fn get_client(connection_string: &str) -> Result<Client, AgentError> {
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
fn normalize_connection_string(db: &str) -> String {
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

fn merge_input_value(script: &mut MongoScript, value: &AgentValue) -> Result<(), AgentError> {
    if matches!(value, AgentValue::Unit) {
        return Ok(());
    }

    match script.operation.as_str() {
        "find" | "find_one" | "count" | "delete_one" | "delete_many" => {
            if script.filter.is_none() {
                script.filter = Some(agent_value_to_document(value)?);
            }
        }
        "insert_one" => {
            if script.document.is_none() {
                script.document = Some(agent_value_to_document(value)?);
            }
        }
        "insert_many" => {
            if script.documents.is_none() {
                if let Some(arr) = value.as_array() {
                    let docs: Result<Vec<Document>, AgentError> =
                        arr.iter().map(agent_value_to_document).collect();
                    script.documents = Some(docs?);
                }
            }
        }
        _ => {}
    }

    Ok(())
}

fn agent_value_to_document(value: &AgentValue) -> Result<Document, AgentError> {
    match agent_value_to_bson(value)? {
        Bson::Document(doc) => Ok(doc),
        other => {
            let mut doc = Document::new();
            doc.insert("value", other);
            Ok(doc)
        }
    }
}

fn agent_value_to_bson(value: &AgentValue) -> Result<Bson, AgentError> {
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

fn bson_to_agent_value(bson: &Bson) -> AgentValue {
    match bson {
        Bson::Null => AgentValue::unit(),
        Bson::Boolean(b) => AgentValue::boolean(*b),
        Bson::Int32(i) => AgentValue::integer(*i as i64),
        Bson::Int64(i) => AgentValue::integer(*i),
        Bson::Double(d) => AgentValue::number(*d),
        Bson::String(s) => AgentValue::string(s.clone()),
        Bson::Array(arr) => {
            let values: Vector<AgentValue> = arr.iter().map(bson_to_agent_value).collect();
            AgentValue::array(values)
        }
        Bson::Document(doc) => {
            let mut map: HashMap<String, AgentValue> = HashMap::new();
            for (k, v) in doc.iter() {
                map.insert(k.clone(), bson_to_agent_value(v));
            }
            AgentValue::object(map)
        }
        Bson::ObjectId(oid) => AgentValue::string(oid.to_hex()),
        Bson::DateTime(dt) => AgentValue::integer(dt.timestamp_millis()),
        Bson::Timestamp(ts) => AgentValue::object(hashmap! {
            "time".into() => AgentValue::integer(ts.time as i64),
            "increment".into() => AgentValue::integer(ts.increment as i64),
        }),
        Bson::Binary(bin) => {
            let arr: Vector<AgentValue> = bin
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

fn documents_to_table(docs: Vec<Document>) -> AgentValue {
    if docs.is_empty() {
        return AgentValue::object(hashmap! {
            "headers".into() => AgentValue::array(Vector::new()),
            "rows".into() => AgentValue::array(Vector::new()),
        });
    }

    // Collect all unique keys from all documents (MongoDB is schemaless)
    let mut all_keys: Vec<String> = Vec::new();
    let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();

    for doc in &docs {
        for key in doc.keys() {
            if seen_keys.insert(key.clone()) {
                all_keys.push(key.clone());
            }
        }
    }

    let headers = AgentValue::array(
        all_keys
            .iter()
            .map(|k| AgentValue::string(k.clone()))
            .collect(),
    );

    let rows: Vector<AgentValue> = docs
        .iter()
        .map(|doc| {
            let cells: Vector<AgentValue> = all_keys
                .iter()
                .map(|key| {
                    doc.get(key)
                        .map(bson_to_agent_value)
                        .unwrap_or_else(AgentValue::unit)
                })
                .collect();
            AgentValue::array(cells)
        })
        .collect();

    AgentValue::object(hashmap! {
        "headers".into() => headers,
        "rows".into() => AgentValue::array(rows),
    })
}

async fn execute_mongo_operation(
    client: &Client,
    script: &MongoScript,
) -> Result<Vec<Document>, AgentError> {
    let db = client.database(&script.database);
    let collection = db.collection::<Document>(&script.collection);

    match script.operation.as_str() {
        "find" => {
            let filter = script.filter.clone().unwrap_or_default();
            let mut options = FindOptions::default();

            if let Some(ref opts) = script.options {
                if let Some(limit) = opts.limit {
                    options.limit = Some(limit);
                }
                if let Some(skip) = opts.skip {
                    options.skip = Some(skip);
                }
                if let Some(ref sort) = opts.sort {
                    options.sort = Some(sort.clone());
                }
                if let Some(ref projection) = opts.projection {
                    options.projection = Some(projection.clone());
                }
            }

            let mut cursor = collection
                .find(filter)
                .with_options(options)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB find error: {}", e)))?;

            let mut docs = Vec::new();
            while let Some(result) = cursor.next().await {
                let doc = result
                    .map_err(|e| AgentError::IoError(format!("MongoDB cursor error: {}", e)))?;
                docs.push(doc);
            }
            Ok(docs)
        }

        "find_one" => {
            let filter = script.filter.clone().unwrap_or_default();
            let mut options = FindOneOptions::default();

            if let Some(ref opts) = script.options {
                if let Some(skip) = opts.skip {
                    options.skip = Some(skip);
                }
                if let Some(ref sort) = opts.sort {
                    options.sort = Some(sort.clone());
                }
                if let Some(ref projection) = opts.projection {
                    options.projection = Some(projection.clone());
                }
            }

            let result = collection
                .find_one(filter)
                .with_options(options)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB find_one error: {}", e)))?;

            Ok(result.into_iter().collect())
        }

        "insert_one" => {
            let doc = script.document.clone().ok_or_else(|| {
                AgentError::InvalidValue("insert_one requires 'document' field".into())
            })?;

            let result = collection
                .insert_one(doc)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB insert_one error: {}", e)))?;

            Ok(vec![doc! {
                "inserted_id": result.inserted_id,
            }])
        }

        "insert_many" => {
            let docs = script.documents.clone().ok_or_else(|| {
                AgentError::InvalidValue("insert_many requires 'documents' field".into())
            })?;

            let result = collection
                .insert_many(docs)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB insert_many error: {}", e)))?;

            let inserted_ids: Vec<Bson> = result.inserted_ids.values().cloned().collect();
            Ok(vec![doc! {
                "inserted_count": inserted_ids.len() as i64,
                "inserted_ids": inserted_ids,
            }])
        }

        "update_one" => {
            let filter = script.filter.clone().unwrap_or_default();
            let update = script.update.clone().ok_or_else(|| {
                AgentError::InvalidValue("update_one requires 'update' field".into())
            })?;

            let mut options = UpdateOptions::default();
            if let Some(ref opts) = script.options {
                if let Some(upsert) = opts.upsert {
                    options.upsert = Some(upsert);
                }
            }

            let result = collection
                .update_one(filter, update)
                .with_options(options)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB update_one error: {}", e)))?;

            Ok(vec![doc! {
                "matched_count": result.matched_count as i64,
                "modified_count": result.modified_count as i64,
            }])
        }

        "update_many" => {
            let filter = script.filter.clone().unwrap_or_default();
            let update = script.update.clone().ok_or_else(|| {
                AgentError::InvalidValue("update_many requires 'update' field".into())
            })?;

            let mut options = UpdateOptions::default();
            if let Some(ref opts) = script.options {
                if let Some(upsert) = opts.upsert {
                    options.upsert = Some(upsert);
                }
            }

            let result = collection
                .update_many(filter, update)
                .with_options(options)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB update_many error: {}", e)))?;

            Ok(vec![doc! {
                "matched_count": result.matched_count as i64,
                "modified_count": result.modified_count as i64,
            }])
        }

        "delete_one" => {
            let filter = script.filter.clone().unwrap_or_default();

            let result = collection
                .delete_one(filter)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB delete_one error: {}", e)))?;

            Ok(vec![doc! {
                "deleted_count": result.deleted_count as i64,
            }])
        }

        "delete_many" => {
            let filter = script.filter.clone().unwrap_or_default();

            let result = collection
                .delete_many(filter)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB delete_many error: {}", e)))?;

            Ok(vec![doc! {
                "deleted_count": result.deleted_count as i64,
            }])
        }

        "aggregate" => {
            let pipeline = script.pipeline.clone().ok_or_else(|| {
                AgentError::InvalidValue("aggregate requires 'pipeline' field".into())
            })?;

            let mut cursor = collection
                .aggregate(pipeline)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB aggregate error: {}", e)))?;

            let mut docs = Vec::new();
            while let Some(result) = cursor.next().await {
                let doc = result
                    .map_err(|e| AgentError::IoError(format!("MongoDB cursor error: {}", e)))?;
                docs.push(doc);
            }
            Ok(docs)
        }

        "count" => {
            let filter = script.filter.clone().unwrap_or_default();

            let count = collection
                .count_documents(filter)
                .await
                .map_err(|e| AgentError::IoError(format!("MongoDB count error: {}", e)))?;

            Ok(vec![doc! {
                "count": count as i64,
            }])
        }

        _ => Err(AgentError::InvalidValue(format!(
            "Unknown operation: {}",
            script.operation
        ))),
    }
}

#[modular_agent(
    title = "Rows",
    category = CATEGORY,
    inputs = [PORT_TABLE],
    outputs = [PORT_ARRAY],
)]
struct RowsAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for RowsAgent {
    fn new(ma: ModularAgent, id: String, spec: AgentSpec) -> Result<Self, AgentError> {
        Ok(Self {
            data: AgentData::new(ma, id, spec),
        })
    }

    async fn process(
        &mut self,
        ctx: AgentContext,
        _port: String,
        value: AgentValue,
    ) -> Result<(), AgentError> {
        let rows = value
            .get_array("rows")
            .ok_or_else(|| AgentError::InvalidValue("Missing 'rows' field".to_string()))?;
        self.output(ctx, PORT_ARRAY, AgentValue::array(rows.clone()))
            .await
    }
}

#[modular_agent(
    title = "Row",
    category = CATEGORY,
    inputs = [PORT_TABLE],
    outputs = [PORT_ARRAY],
    integer_config(name = "index"),
)]
struct RowAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for RowAgent {
    fn new(ma: ModularAgent, id: String, spec: AgentSpec) -> Result<Self, AgentError> {
        Ok(Self {
            data: AgentData::new(ma, id, spec),
        })
    }

    async fn process(
        &mut self,
        ctx: AgentContext,
        _port: String,
        value: AgentValue,
    ) -> Result<(), AgentError> {
        let index = self.configs()?.get_integer("index")? as usize;
        let row = value
            .get_array("rows")
            .ok_or_else(|| AgentError::InvalidValue("Missing 'rows' field".to_string()))?
            .get(index)
            .ok_or_else(|| {
                AgentError::InvalidValue(format!("Row index {} out of bounds", index))
            })?;
        self.output(ctx, PORT_ARRAY, row.clone()).await
    }
}

#[modular_agent(
    title = "Select",
    category = CATEGORY,
    inputs = [PORT_TABLE],
    outputs = [PORT_ARRAY],
    string_config(name = "cols"),
)]
struct SelectAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for SelectAgent {
    fn new(ma: ModularAgent, id: String, spec: AgentSpec) -> Result<Self, AgentError> {
        Ok(Self {
            data: AgentData::new(ma, id, spec),
        })
    }

    async fn process(
        &mut self,
        ctx: AgentContext,
        _port: String,
        value: AgentValue,
    ) -> Result<(), AgentError> {
        let cols = self
            .configs()?
            .get_string("cols")?
            .split(',')
            .map(|s| s.trim().to_string())
            .collect::<Vec<String>>();
        let headers = value
            .get_array("headers")
            .ok_or_else(|| AgentError::InvalidValue("Missing 'headers' field".to_string()))?;
        let col_indices: Vec<usize> = cols
            .iter()
            .map(|col| {
                headers
                    .iter()
                    .position(|h| h.as_str().map_or(false, |hs| hs == col))
                    .ok_or_else(|| AgentError::InvalidValue(format!("Column '{}' not found", col)))
            })
            .collect::<Result<Vec<usize>, AgentError>>()?;

        let arr = value
            .get_array("rows")
            .ok_or_else(|| AgentError::InvalidValue("Missing 'rows' field".to_string()))?
            .iter()
            .map(|row| {
                let row_array = row
                    .as_array()
                    .ok_or_else(|| AgentError::InvalidValue("Row is not an array".to_string()))?;
                let selected_cells: im::Vector<AgentValue> = col_indices
                    .iter()
                    .map(|&i| {
                        row_array
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| AgentValue::unit())
                    })
                    .collect();
                Ok(AgentValue::array(selected_cells))
            })
            .collect::<Result<im::Vector<AgentValue>, AgentError>>()?;

        if arr.len() == 1 {
            self.output(ctx, PORT_ARRAY, arr[0].clone()).await
        } else {
            self.output(ctx, PORT_ARRAY, AgentValue::array(arr)).await
        }
    }
}
