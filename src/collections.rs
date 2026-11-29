use futures_util::TryStreamExt;
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Database;
use mongodb::results::{CollectionSpecification, CollectionType};
use serde_json::json;

use crate::connection::database;
use crate::params::Params;
use crate::{CATEGORY, CONFIG_CONNECTION, KEY_DATABASE, PORT_ARRAY, PORT_VALUE, io_err};

/// Lists the collections in a MongoDB database.
///
/// The starting point for exploring an unfamiliar database: follow it with
/// MongoDB Find (using a small `limit`) to see what the documents of a
/// collection look like, and MongoDB Distinct to see the values a field takes.
///
/// The input is a request object. `database` can be left empty in the
/// configuration and supplied by the request; when it is filled in, the
/// request cannot override it. A request key this module does not know is an
/// error, and an input that is not an object simply triggers the listing.
///
/// # Ports
/// - Input `value`: Request object, optionally with `database`
/// - Output `array`: One `{"name": ..., "type": ...}` object per collection,
///   sorted by name; `type` is `collection`, `view` or `timeseries`
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
#[modular_agent(
    title = "MongoDB List Collections",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
)]
struct MongoDbListCollectionsModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbListCollectionsModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(self.configs()?, &value, &[KEY_DATABASE])?;
        let database = database(self, &params).await?;

        let out = do_list_collections(&database).await?;
        self.output(ctx, PORT_ARRAY, out).await
    }
}

pub(crate) async fn do_list_collections(database: &Database) -> Result<Value> {
    let cursor = database
        .list_collections()
        .await
        .map_err(|e| io_err("list_collections", e))?;
    let mut specs: Vec<CollectionSpecification> = cursor
        .try_collect()
        .await
        .map_err(|e| io_err("list_collections", e))?;
    specs.sort_by(|a, b| a.name.cmp(&b.name));

    let collections: Vec<serde_json::Value> = specs
        .into_iter()
        .map(|spec| {
            let kind = match spec.collection_type {
                CollectionType::Collection => "collection",
                CollectionType::View => "view",
                CollectionType::Timeseries => "timeseries",
                // The driver marks the enum non-exhaustive.
                _ => "unknown",
            };
            json!({ "name": spec.name, "type": kind })
        })
        .collect();
    Value::from_json(serde_json::Value::Array(collections))
}

#[cfg(test)]
mod tests {
    use bson::doc;

    use super::*;
    use crate::connection::test_support::{test_collection, test_database};

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn lists_created_collections() {
        let collection = test_collection("list_collections").await;
        collection.insert_one(doc! {"a": 1}).await.unwrap();

        let listed = do_list_collections(&test_database().await).await.unwrap();
        let entry = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry.get_str("name") == Some(collection.name()))
            .expect("the new collection is listed");
        assert_eq!(entry.get_str("type"), Some("collection"));
        collection.drop().await.unwrap();
    }
}
