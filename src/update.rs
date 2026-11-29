use bson::{Bson, Document, doc};
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Collection;
use mongodb::options::UpdateModifications;
use mongodb::results::UpdateResult;
use serde_json::json;

use crate::connection::collection;
use crate::ejson::{into_document, into_documents};
use crate::params::{Params, check_write_filter};
use crate::{
    CATEGORY, CONFIG_ALLOW_EMPTY_FILTER, CONFIG_CONNECTION, CONFIG_UPSERT, KEY_COLLECTION,
    KEY_DATABASE, KEY_FILTER, PORT_OBJECT, PORT_VALUE, invalid, io_err,
};

static KEY_UPDATE: &str = "update";
static KEY_REPLACEMENT: &str = "replacement";

/// Updates the first document in a MongoDB collection that matches a filter.
///
/// The update is a document of update operators such as
/// `{"$set": {"status": "shipped"}, "$inc": {"version": 1}}`, or an array of
/// aggregation stages. To swap the whole document instead, use MongoDB
/// Replace One.
///
/// The input is a request object. `database`, `collection`, `filter` and
/// `update` can be left empty in the configuration and supplied by the request
/// under the same key; a setting that is filled in always wins, so the request
/// cannot override it. A request key this module does not know is an error.
///
/// A filter is required and must not be empty, so the module never updates an
/// arbitrary document by accident. Filters and updates use MongoDB Extended
/// JSON: `{"_id": {"$oid": "..."}}` addresses a document by the id that
/// MongoDB Find emitted.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`, `update`
/// - Output `object`: `{"matched_count": ..., "modified_count": ...}`, plus
///   `upserted_id` when the update inserted a document
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON selecting the document to update
/// - `update`: Update operators as JSON, e.g. `{"$set": {"status": "done"}}`
/// - `upsert`: Insert a new document when nothing matches (default: false)
///
/// # Example
/// The input
/// `{"filter": {"_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}}, "update": {"$set": {"status": "shipped"}}}`
/// outputs `{"matched_count": 1, "modified_count": 1}`.
#[modular_agent(
    title = "MongoDB Update One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    text_config(name = KEY_UPDATE),
    boolean_config(name = CONFIG_UPSERT, default = false),
)]
struct MongoDbUpdateOneModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbUpdateOneModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let configs = self.configs()?;
        let params = Params::new(
            configs,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_FILTER, KEY_UPDATE],
        )?;
        let collection = collection(self, &params).await?;
        let filter = params.write_filter(false)?;
        let update = update_modifications(&params)?;
        let upsert = configs.get_bool_or(CONFIG_UPSERT, false);

        let out = do_update_one(&collection, filter, update, upsert).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

/// Updates every document in a MongoDB collection that matches a filter.
///
/// The update is a document of update operators such as
/// `{"$set": {"archived": true}}`, or an array of aggregation stages.
///
/// The input is a request object. `database`, `collection`, `filter` and
/// `update` can be left empty in the configuration and supplied by the request
/// under the same key; a setting that is filled in always wins, so the request
/// cannot override it. A request key this module does not know is an error.
///
/// A filter is required. An empty filter `{}` — which would update the whole
/// collection — is refused unless `allow_empty_filter` is on. Filters and
/// updates use MongoDB Extended JSON (`{"$oid": "..."}`, `{"$date": "..."}`).
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`, `update`
/// - Output `object`: `{"matched_count": ..., "modified_count": ...}`, plus
///   `upserted_id` when the update inserted a document
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON selecting the documents to update
/// - `update`: Update operators as JSON, e.g. `{"$set": {"archived": true}}`
/// - `upsert`: Insert a new document when nothing matches (default: false)
/// - `allow_empty_filter`: Accept the filter `{}` and update every document
///   (default: false)
#[modular_agent(
    title = "MongoDB Update Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    text_config(name = KEY_UPDATE),
    boolean_config(name = CONFIG_UPSERT, default = false),
    boolean_config(name = CONFIG_ALLOW_EMPTY_FILTER, default = false),
)]
struct MongoDbUpdateManyModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbUpdateManyModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let configs = self.configs()?;
        let params = Params::new(
            configs,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_FILTER, KEY_UPDATE],
        )?;
        let collection = collection(self, &params).await?;
        let filter = params.write_filter(configs.get_bool_or(CONFIG_ALLOW_EMPTY_FILTER, false))?;
        let update = update_modifications(&params)?;
        let upsert = configs.get_bool_or(CONFIG_UPSERT, false);

        let out = do_update_many(&collection, filter, update, upsert).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

/// Replaces one document in a MongoDB collection with a new one.
///
/// Unlike an update, the replacement is the complete new document: fields it
/// does not mention are removed. The usual flow is MongoDB Find One, edit the
/// result, and pass it here as `replacement` — when no filter is given, the
/// document with the replacement's `_id` is the one replaced.
///
/// The input is a request object. `database`, `collection` and `filter` can be
/// left empty in the configuration and supplied by the request under the same
/// key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error.
///
/// An explicit filter must not be empty. Filters and the replacement use
/// MongoDB Extended JSON (`{"$oid": "..."}`, `{"$date": "..."}`). Numbers are
/// written back as the narrowest type that holds them, so a 64-bit integer
/// that fits in 32 bits is stored as a 32-bit one.
///
/// # Ports
/// - Input `value`: Request object with `replacement`, and optionally
///   `database`, `collection` and `filter`
/// - Output `object`: `{"matched_count": ..., "modified_count": ...}`, plus
///   `upserted_id` when the replacement was inserted as a new document
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON selecting the document to replace
///   (default: the replacement's `_id`)
/// - `upsert`: Insert the replacement when nothing matches (default: false)
#[modular_agent(
    title = "MongoDB Replace One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    boolean_config(name = CONFIG_UPSERT, default = false),
)]
struct MongoDbReplaceOneModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbReplaceOneModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let configs = self.configs()?;
        let params = Params::new(
            configs,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_FILTER, KEY_REPLACEMENT],
        )?;
        let collection = collection(self, &params).await?;
        let replacement = params
            .document(KEY_REPLACEMENT)?
            .ok_or_else(|| invalid(KEY_REPLACEMENT, "required: the new document"))?;
        let filter = replace_filter(params.document(KEY_FILTER)?, &replacement)?;
        let upsert = configs.get_bool_or(CONFIG_UPSERT, false);

        let out = do_replace_one(&collection, filter, replacement, upsert).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

/// An update is either a document of update operators or an aggregation
/// pipeline; the JSON shape tells them apart.
fn update_modifications(params: &Params<'_>) -> Result<UpdateModifications> {
    match params.bson(KEY_UPDATE)? {
        None => Err(invalid(
            KEY_UPDATE,
            "required: set the config or pass it in the request",
        )),
        Some(pipeline @ Bson::Array(_)) => {
            into_documents(KEY_UPDATE, pipeline).map(UpdateModifications::Pipeline)
        }
        Some(other) => into_document(KEY_UPDATE, other).map(UpdateModifications::Document),
    }
}

/// Without an explicit filter, a replacement addresses the document it was
/// read from, through its `_id`.
fn replace_filter(filter: Option<Document>, replacement: &Document) -> Result<Document> {
    match filter {
        Some(filter) => check_write_filter(filter, false),
        None => match replacement.get("_id") {
            Some(id) => Ok(doc! {"_id": id.clone()}),
            None => Err(invalid(
                KEY_FILTER,
                "required when the replacement has no _id",
            )),
        },
    }
}

fn update_result(result: UpdateResult) -> Result<Value> {
    let mut out = json!({
        "matched_count": result.matched_count,
        "modified_count": result.modified_count,
    });
    if let Some(id) = result.upserted_id {
        out["upserted_id"] = id.into_relaxed_extjson();
    }
    Value::from_json(out)
}

pub(crate) async fn do_update_one(
    collection: &Collection<Document>,
    filter: Document,
    update: UpdateModifications,
    upsert: bool,
) -> Result<Value> {
    let result = collection
        .update_one(filter, update)
        .upsert(upsert)
        .await
        .map_err(|e| io_err("update_one", e))?;
    update_result(result)
}

pub(crate) async fn do_update_many(
    collection: &Collection<Document>,
    filter: Document,
    update: UpdateModifications,
    upsert: bool,
) -> Result<Value> {
    let result = collection
        .update_many(filter, update)
        .upsert(upsert)
        .await
        .map_err(|e| io_err("update_many", e))?;
    update_result(result)
}

pub(crate) async fn do_replace_one(
    collection: &Collection<Document>,
    filter: Document,
    replacement: Document,
    upsert: bool,
) -> Result<Value> {
    let result = collection
        .replace_one(filter, replacement)
        .upsert(upsert)
        .await
        .map_err(|e| io_err("replace_one", e))?;
    update_result(result)
}

#[cfg(test)]
mod tests {
    use modular_agent_core::ModuleConfigs;
    use mongodb::options::FindOneOptions;

    use super::*;
    use crate::connection::test_support::test_collection;
    use crate::ejson::json_to_bson;
    use crate::find::do_find_one;

    #[test]
    fn replacement_id_is_the_default_filter() {
        let replacement = doc! {"_id": 7, "name": "alice"};
        assert_eq!(replace_filter(None, &replacement).unwrap(), doc! {"_id": 7});
        assert_eq!(
            replace_filter(Some(doc! {"name": "bob"}), &replacement).unwrap(),
            doc! {"name": "bob"}
        );
        assert!(replace_filter(Some(doc! {}), &replacement).is_err());
        assert!(replace_filter(None, &doc! {"name": "alice"}).is_err());
    }

    #[test]
    fn update_shape_selects_operators_or_pipeline() {
        let configs = ModuleConfigs::new();
        let modifications = |update: serde_json::Value| {
            let request = Value::from_json(json!({ "update": update })).unwrap();
            let params = Params::new(&configs, &request, &[KEY_UPDATE]).unwrap();
            update_modifications(&params)
        };

        assert!(matches!(
            modifications(json!({"$set": {"a": 1}})).unwrap(),
            UpdateModifications::Document(_)
        ));
        assert!(matches!(
            modifications(json!([{"$set": {"a": 1}}])).unwrap(),
            UpdateModifications::Pipeline(stages) if stages.len() == 1
        ));
        assert!(modifications(json!(3)).is_err());
        assert!(modifications(json!(null)).is_err(), "missing update");
    }

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn updates_and_upserts() {
        let collection = test_collection("update").await;
        collection
            .insert_many([
                doc! {"kind": "a", "n": 1},
                doc! {"kind": "a", "n": 2},
                doc! {"kind": "b", "n": 3},
            ])
            .await
            .unwrap();

        let one = do_update_one(
            &collection,
            doc! {"kind": "a"},
            doc! {"$set": {"seen": true}}.into(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            one.to_json(),
            json!({"matched_count": 1, "modified_count": 1})
        );

        let many = do_update_many(
            &collection,
            doc! {"kind": "a"},
            doc! {"$inc": {"n": 10}}.into(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            many.to_json(),
            json!({"matched_count": 2, "modified_count": 2})
        );

        let upserted = do_update_one(
            &collection,
            doc! {"kind": "c"},
            doc! {"$set": {"n": 0}}.into(),
            true,
        )
        .await
        .unwrap();
        assert_eq!(upserted.get_i64("matched_count"), Some(0));
        let id = upserted.get("upserted_id").unwrap().to_json();
        assert!(id["$oid"].is_string(), "{id}");
        collection.drop().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn a_found_document_can_be_edited_and_replaced() {
        let collection = test_collection("replace").await;
        collection
            .insert_one(doc! {"name": "alice", "age": 30, "at": bson::DateTime::now()})
            .await
            .unwrap();

        // Find One -> edit -> Replace One, through the same JSON a patch sees.
        let found = do_find_one(&collection, doc! {}, FindOneOptions::default())
            .await
            .unwrap();
        let mut edited = found.to_json();
        edited["age"] = json!(31);
        let replacement =
            into_document("replacement", json_to_bson("replacement", edited).unwrap()).unwrap();
        let filter = replace_filter(None, &replacement).unwrap();

        let out = do_replace_one(&collection, filter, replacement, false)
            .await
            .unwrap();
        assert_eq!(
            out.to_json(),
            json!({"matched_count": 1, "modified_count": 1})
        );

        let stored = collection.find_one(doc! {}).await.unwrap().unwrap();
        assert_eq!(stored.get_i32("age").unwrap(), 31);
        assert!(stored.get_object_id("_id").is_ok());
        assert!(stored.get_datetime("at").is_ok());
        assert_eq!(collection.count_documents(doc! {}).await.unwrap(), 1);
        collection.drop().await.unwrap();
    }
}
