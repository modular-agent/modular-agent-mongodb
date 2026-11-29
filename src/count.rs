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
    CATEGORY, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, KEY_FILTER, PORT_OBJECT, PORT_VALUE,
    io_err,
};

/// Counts the documents in a MongoDB collection that match a filter.
///
/// The input is a request object. Every setting below except `connection` can
/// be left empty in the configuration and supplied by the request under the
/// same key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error, and an
/// input that is not an object simply triggers the count with the configured
/// settings. Without a filter every document is counted.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `filter`
/// - Output `object`: `{"count": <number of matching documents>}`
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `filter`: Query filter as JSON, in MongoDB Extended JSON, e.g.
///   `{"status": "active"}`
#[modular_agent(
    title = "MongoDB Count",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_FILTER),
)]
struct MongoDbCountModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbCountModule {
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
        let filter = params.document(KEY_FILTER)?.unwrap_or_default();

        let out = do_count(&collection, filter).await?;
        self.output(ctx, PORT_OBJECT, out).await
    }
}

pub(crate) async fn do_count(collection: &Collection<Document>, filter: Document) -> Result<Value> {
    let count = collection
        .count_documents(filter)
        .await
        .map_err(|e| io_err("count", e))?;
    Value::from_json(json!({ "count": count }))
}

#[cfg(test)]
mod tests {
    use bson::doc;

    use super::*;
    use crate::connection::test_support::test_collection;

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn counts_matching_documents() {
        let collection = test_collection("count").await;
        collection
            .insert_many([doc! {"kind": "a"}, doc! {"kind": "a"}, doc! {"kind": "b"}])
            .await
            .unwrap();

        let all = do_count(&collection, doc! {}).await.unwrap();
        assert_eq!(all.get_i64("count"), Some(3));
        let some = do_count(&collection, doc! {"kind": "a"}).await.unwrap();
        assert_eq!(some.get_i64("count"), Some(2));
        collection.drop().await.unwrap();
    }
}
