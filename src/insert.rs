use bson::Document;
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Collection;
use serde_json::json;

use crate::connection::collection;
use crate::params::Params;
use crate::{
    CATEGORY, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, PORT_OBJECT, PORT_VALUE, invalid,
    io_err,
};

static KEY_DOCUMENT: &str = "document";
static KEY_DOCUMENTS: &str = "documents";

/// Inserts one document into a MongoDB collection.
///
/// The input is a request object carrying the document under `document`.
/// `database` and `collection` can be left empty in the configuration and
/// supplied by the request under the same key; when they are filled in, the
/// request cannot override them. A request key this module does not know is
/// an error.
///
/// The document uses MongoDB Extended JSON, so `{"$date": "..."}` stores a
/// real date and `{"$oid": "..."}` an ObjectId. Without an `_id`, MongoDB
/// generates one; inserting an `_id` that already exists fails.
///
/// # Ports
/// - Input `value`: Request object with `document`, and optionally `database`
///   and `collection`
/// - Output `object`: `{"inserted_id": ...}` — for a generated id,
///   `{"$oid": "..."}`, usable as-is in a later `{"_id": ...}` filter
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
///
/// # Example
/// With `collection` set to `users`, the input
/// `{"document": {"name": "alice", "joined": {"$date": "2026-11-29T00:00:00Z"}}}`
/// outputs `{"inserted_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}}`.
#[modular_agent(
    title = "MongoDB Insert One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
)]
struct MongoDbInsertOneModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbInsertOneModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_DOCUMENT],
        )?;
        let collection = collection(self, &params).await?;
        let document = params
            .document(KEY_DOCUMENT)?
            .ok_or_else(|| invalid(KEY_DOCUMENT, "required: the document to insert"))?;

        let out = do_insert_one(&collection, document).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

/// Inserts several documents into a MongoDB collection.
///
/// The input is a request object carrying an array of documents under
/// `documents`. `database` and `collection` can be left empty in the
/// configuration and supplied by the request under the same key; when they
/// are filled in, the request cannot override them. A request key this module
/// does not know is an error.
///
/// Documents use MongoDB Extended JSON (`{"$date": "..."}`, `{"$oid": "..."}`).
/// They are inserted in order, and the first failure — a duplicate `_id`, for
/// instance — stops the insert: earlier documents stay, later ones are not
/// written.
///
/// # Ports
/// - Input `value`: Request object with `documents`, and optionally
///   `database` and `collection`
/// - Output `object`: `{"inserted_count": ..., "inserted_ids": [...]}`, the
///   ids in the order the documents were given
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
#[modular_agent(
    title = "MongoDB Insert Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
)]
struct MongoDbInsertManyModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbInsertManyModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_DOCUMENTS],
        )?;
        let collection = collection(self, &params).await?;
        let documents = params
            .documents(KEY_DOCUMENTS)?
            .filter(|documents| !documents.is_empty())
            .ok_or_else(|| {
                invalid(
                    KEY_DOCUMENTS,
                    "required: a non-empty array of documents to insert",
                )
            })?;

        let out = do_insert_many(&collection, documents).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

pub(crate) async fn do_insert_one(
    collection: &Collection<Document>,
    document: Document,
) -> Result<Value> {
    let result = collection
        .insert_one(document)
        .await
        .map_err(|e| io_err("insert_one", e))?;
    Value::from_json(json!({
        "inserted_id": result.inserted_id.into_relaxed_extjson(),
    }))
}

pub(crate) async fn do_insert_many(
    collection: &Collection<Document>,
    documents: Vec<Document>,
) -> Result<Value> {
    let result = collection
        .insert_many(documents)
        .await
        .map_err(|e| io_err("insert_many", e))?;

    // The driver reports ids in a map keyed by input position.
    let mut ids: Vec<_> = result.inserted_ids.into_iter().collect();
    ids.sort_by_key(|(index, _)| *index);
    let ids: Vec<serde_json::Value> = ids
        .into_iter()
        .map(|(_, id)| id.into_relaxed_extjson())
        .collect();

    Value::from_json(json!({
        "inserted_count": ids.len(),
        "inserted_ids": ids,
    }))
}

#[cfg(test)]
mod tests {
    use bson::doc;
    use serde_json::json;

    use super::*;
    use crate::connection::test_support::test_collection;

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn inserts_report_their_ids() {
        let collection = test_collection("insert").await;

        let one = do_insert_one(&collection, doc! {"name": "alice"})
            .await
            .unwrap();
        let id = one.get("inserted_id").unwrap().to_json();
        assert!(id["$oid"].is_string(), "{id}");

        let many = do_insert_many(
            &collection,
            vec![doc! {"_id": "b", "n": 1}, doc! {"_id": "a", "n": 2}],
        )
        .await
        .unwrap();
        assert_eq!(
            many.to_json(),
            json!({"inserted_count": 2, "inserted_ids": ["b", "a"]})
        );

        assert!(
            do_insert_one(&collection, doc! {"_id": "a"}).await.is_err(),
            "duplicate _id"
        );
        assert_eq!(collection.count_documents(doc! {}).await.unwrap(), 3);
        collection.drop().await.unwrap();
    }
}
