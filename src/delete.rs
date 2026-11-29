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
    CATEGORY, CONFIG_ALLOW_EMPTY_FILTER, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE,
    KEY_FILTER, PORT_OBJECT, PORT_VALUE, io_err,
};

/// Deletes the first document in a MongoDB collection that matches a filter.
///
/// The input is a request object. `database`, `collection` and `filter` can be
/// left empty in the configuration and supplied by the request under the same
/// key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error.
///
/// A filter is required and must not be empty, so the module never deletes an
/// arbitrary document by accident. Filters use MongoDB Extended JSON:
/// `{"_id": {"$oid": "..."}}` addresses a document by the id that MongoDB Find
/// emitted. Deleting nothing is not an error; check `deleted_count`.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`
/// - Output `object`: `{"deleted_count": 0 or 1}`
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON selecting the document to delete
#[modular_agent(
    title = "MongoDB Delete One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
)]
struct MongoDbDeleteOneModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbDeleteOneModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_FILTER],
        )?;
        let collection = collection(self, &params).await?;
        let filter = params.write_filter(false)?;

        let out = do_delete_one(&collection, filter).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

/// Deletes every document in a MongoDB collection that matches a filter.
///
/// The input is a request object. `database`, `collection` and `filter` can be
/// left empty in the configuration and supplied by the request under the same
/// key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error.
///
/// A filter is required. An empty filter `{}` — which would empty the whole
/// collection — is refused unless `allow_empty_filter` is on. Filters use
/// MongoDB Extended JSON (`{"$oid": "..."}`, `{"$date": "..."}`).
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`
/// - Output `object`: `{"deleted_count": <number of documents deleted>}`
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON selecting the documents to delete
/// - `allow_empty_filter`: Accept the filter `{}` and delete every document
///   (default: false)
#[modular_agent(
    title = "MongoDB Delete Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
    boolean_config(name = CONFIG_ALLOW_EMPTY_FILTER, default = false),
)]
struct MongoDbDeleteManyModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbDeleteManyModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let configs = self.configs()?;
        let params = Params::new(configs, &value, &[KEY_DATABASE, KEY_COLLECTION, KEY_FILTER])?;
        let collection = collection(self, &params).await?;
        let filter = params.write_filter(configs.get_bool_or(CONFIG_ALLOW_EMPTY_FILTER, false))?;

        let out = do_delete_many(&collection, filter).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

pub(crate) async fn do_delete_one(
    collection: &Collection<Document>,
    filter: Document,
) -> Result<Value> {
    let result = collection
        .delete_one(filter)
        .await
        .map_err(|e| io_err("delete_one", e))?;
    Value::from_json(json!({ "deleted_count": result.deleted_count }))
}

pub(crate) async fn do_delete_many(
    collection: &Collection<Document>,
    filter: Document,
) -> Result<Value> {
    let result = collection
        .delete_many(filter)
        .await
        .map_err(|e| io_err("delete_many", e))?;
    Value::from_json(json!({ "deleted_count": result.deleted_count }))
}

#[cfg(test)]
mod tests {
    use bson::doc;

    use super::*;
    use crate::connection::test_support::test_collection;

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn deletes_one_or_many() {
        let collection = test_collection("delete").await;
        collection
            .insert_many([
                doc! {"kind": "a"},
                doc! {"kind": "a"},
                doc! {"kind": "a"},
                doc! {"kind": "b"},
            ])
            .await
            .unwrap();

        let one = do_delete_one(&collection, doc! {"kind": "a"})
            .await
            .unwrap();
        assert_eq!(one.get_i64("deleted_count"), Some(1));

        let many = do_delete_many(&collection, doc! {"kind": "a"})
            .await
            .unwrap();
        assert_eq!(many.get_i64("deleted_count"), Some(2));

        let none = do_delete_one(&collection, doc! {"kind": "zzz"})
            .await
            .unwrap();
        assert_eq!(none.get_i64("deleted_count"), Some(0));
        assert_eq!(collection.count_documents(doc! {}).await.unwrap(), 1);
        collection.drop().await.unwrap();
    }
}
