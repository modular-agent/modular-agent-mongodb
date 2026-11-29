use bson::Document;
use futures_util::TryStreamExt;
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Collection;
use mongodb::options::{FindOneOptions, FindOptions};

use crate::connection::{GLOBAL_DATABASE, GLOBAL_URI, collection};
use crate::ejson::{document_to_value, documents_to_value};
use crate::params::Params;
use crate::{
    CATEGORY, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, KEY_FILTER, PORT_ARRAY, PORT_OBJECT,
    PORT_VALUE, invalid, io_err,
};

static KEY_SORT: &str = "sort";
static KEY_PROJECTION: &str = "projection";
static KEY_LIMIT: &str = "limit";
static KEY_SKIP: &str = "skip";

/// Finds the documents in a MongoDB collection that match a filter.
///
/// The input is a request object. Every setting below except `connection` can
/// be left empty in the configuration and supplied by the request under the
/// same key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error, and an
/// input that is not an object simply triggers the query with the configured
/// settings. Without a filter every document matches.
///
/// Documents are emitted in MongoDB Extended JSON: an ObjectId is
/// `{"$oid": "..."}` and a date is `{"$date": "..."}`. The same notation is
/// accepted in filters, so a result can be fed straight back into another
/// MongoDB module, and dates can be compared:
/// `{"created_at": {"$gte": {"$date": "2026-01-01T00:00:00Z"}}}`.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`, `sort`, `projection`, `limit`, `skip`
/// - Output `array`: Matching documents
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI`, then the `MONGODB_URI` environment variable, then
///   `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON, e.g. `{"status": "active"}`
/// - `sort`: Sort specification as JSON, e.g. `{"created_at": -1}`. For a
///   compound sort passed in a request, use an array of single-key objects:
///   `[{"status": 1}, {"created_at": -1}]`
/// - `projection`: Fields to include or exclude as JSON, e.g. `{"name": 1}`
/// - `limit`: Maximum number of documents to return (0: no limit)
/// - `skip`: Number of matching documents to skip
///
/// # Global Configuration
/// - `MongoDB URI`: Connection used by every MongoDB module whose `connection`
///   is empty
/// - `Default Database`: Database used by every MongoDB module that names none
///
/// # Example
/// With `database` and `collection` configured, the input
/// `{"filter": {"status": "paid"}, "limit": 5}` returns up to five paid orders.
#[modular_agent(
    title = "MongoDB Find",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    text_config(name = KEY_SORT),
    text_config(name = KEY_PROJECTION),
    integer_config(name = KEY_LIMIT, default = 0, description = "0: no limit"),
    integer_config(name = KEY_SKIP, default = 0),
    custom_global_config(name = GLOBAL_URI, type_ = "password", default = Value::string(""), title = "MongoDB URI"),
    string_global_config(name = GLOBAL_DATABASE, title = "Default Database"),
)]
pub(crate) struct MongoDbFindModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbFindModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[
                KEY_DATABASE,
                KEY_COLLECTION,
                KEY_FILTER,
                KEY_SORT,
                KEY_PROJECTION,
                KEY_LIMIT,
                KEY_SKIP,
            ],
        )?;
        let collection = collection(self, &params).await?;

        let mut options = FindOptions::default();
        options.sort = params.sort(KEY_SORT)?;
        options.projection = params.document(KEY_PROJECTION)?;
        options.limit = params
            .count(KEY_LIMIT)?
            .map(|limit| {
                i64::try_from(limit).map_err(|_| invalid(KEY_LIMIT, format!("too large: {limit}")))
            })
            .transpose()?;
        options.skip = params.count(KEY_SKIP)?;
        let filter = params.document(KEY_FILTER)?.unwrap_or_default();

        let out = do_find(&collection, filter, options).await?;
        self.output(ctx, PORT_ARRAY, out).await
    }
}

/// Finds the first document in a MongoDB collection that matches a filter.
///
/// The input is a request object. Every setting below except `connection` can
/// be left empty in the configuration and supplied by the request under the
/// same key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error, and an
/// input that is not an object simply triggers the query with the configured
/// settings.
///
/// The document is emitted in MongoDB Extended JSON (`{"$oid": "..."}`,
/// `{"$date": "..."}`), so it can be edited and passed to MongoDB Replace One
/// as the `replacement`, or its `_id` used as a filter. When nothing matches,
/// the output is unit rather than an error.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`, `sort`, `projection`, `skip`
/// - Output `object`: The matching document, or unit when there is none
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON, e.g. `{"_id": {"$oid": "665f..."}}`
/// - `sort`: Sort specification as JSON; decides which match is "first"
/// - `projection`: Fields to include or exclude as JSON
/// - `skip`: Number of matching documents to skip
#[modular_agent(
    title = "MongoDB Find One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    text_config(name = KEY_SORT),
    text_config(name = KEY_PROJECTION),
    integer_config(name = KEY_SKIP, default = 0),
)]
struct MongoDbFindOneModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbFindOneModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[
                KEY_DATABASE,
                KEY_COLLECTION,
                KEY_FILTER,
                KEY_SORT,
                KEY_PROJECTION,
                KEY_SKIP,
            ],
        )?;
        let collection = collection(self, &params).await?;

        let mut options = FindOneOptions::default();
        options.sort = params.sort(KEY_SORT)?;
        options.projection = params.document(KEY_PROJECTION)?;
        options.skip = params.count(KEY_SKIP)?;
        let filter = params.document(KEY_FILTER)?.unwrap_or_default();

        let out = do_find_one(&collection, filter, options).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

pub(crate) async fn do_find(
    collection: &Collection<Document>,
    filter: Document,
    options: FindOptions,
) -> Result<Value> {
    let cursor = collection
        .find(filter)
        .with_options(options)
        .await
        .map_err(|e| io_err("find", e))?;
    let docs: Vec<Document> = cursor.try_collect().await.map_err(|e| io_err("find", e))?;
    documents_to_value(docs)
}

pub(crate) async fn do_find_one(
    collection: &Collection<Document>,
    filter: Document,
    options: FindOneOptions,
) -> Result<Value> {
    let found = collection
        .find_one(filter)
        .with_options(options)
        .await
        .map_err(|e| io_err("find_one", e))?;
    match found {
        Some(doc) => document_to_value(doc),
        None => Ok(Value::unit()),
    }
}

#[cfg(test)]
mod tests {
    use bson::doc;
    use serde_json::json;

    use super::*;
    use crate::connection::test_support::test_collection;
    use crate::ejson::{into_document, json_to_bson};

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn find_sorts_limits_and_projects() {
        let collection = test_collection("find").await;
        collection
            .insert_many([
                doc! {"name": "alice", "age": 30},
                doc! {"name": "bob", "age": 25},
                doc! {"name": "carol", "age": 41},
            ])
            .await
            .unwrap();

        let mut options = FindOptions::default();
        options.sort = Some(doc! {"age": -1});
        options.limit = Some(2);
        options.projection = Some(doc! {"name": 1, "_id": 0});
        let found = do_find(&collection, doc! {"age": {"$gte": 26}}, options)
            .await
            .unwrap();

        assert_eq!(
            found.to_json(),
            json!([{"name": "carol"}, {"name": "alice"}])
        );
        collection.drop().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn found_ids_and_dates_work_as_filters() {
        let collection = test_collection("find_round_trip").await;
        let date = |s: &str| bson::DateTime::parse_rfc3339_str(s).unwrap();
        collection
            .insert_many([
                doc! {"name": "old", "at": date("2026-01-15T00:00:00Z")},
                doc! {"name": "new", "at": date("2026-11-15T00:00:00Z")},
            ])
            .await
            .unwrap();

        // A date range written the way a patch or an LLM would write it.
        let range = json!({"at": {"$gte": {"$date": "2026-06-01T00:00:00Z"}}});
        let filter = into_document("filter", json_to_bson("filter", range).unwrap()).unwrap();
        let found = do_find_one(&collection, filter, FindOneOptions::default())
            .await
            .unwrap();
        assert_eq!(found.get_str("name"), Some("new"));
        assert_eq!(
            found.get("at").unwrap().to_json(),
            json!({"$date": "2026-11-15T00:00:00Z"})
        );

        // The emitted _id, passed back unchanged, finds the same document.
        let id = found.get("_id").unwrap().to_json();
        assert!(id["$oid"].is_string(), "{id}");
        let by_id = into_document(
            "filter",
            json_to_bson("filter", json!({"_id": id})).unwrap(),
        )
        .unwrap();
        let again = do_find_one(&collection, by_id, FindOneOptions::default())
            .await
            .unwrap();
        assert_eq!(again.get_str("name"), Some("new"));

        let missing = do_find_one(
            &collection,
            doc! {"name": "nobody"},
            FindOneOptions::default(),
        )
        .await
        .unwrap();
        assert!(missing.is_unit());
        collection.drop().await.unwrap();
    }
}
