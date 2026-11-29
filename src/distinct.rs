use bson::{Bson, Document};
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Collection;

use crate::connection::collection;
use crate::ejson::bson_to_value;
use crate::params::Params;
use crate::{
    CATEGORY, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, KEY_FILTER, PORT_ARRAY, PORT_VALUE,
    invalid, io_err,
};

static KEY_FIELD: &str = "field";

/// Lists the distinct values a field takes across a MongoDB collection.
///
/// Useful for learning what a collection holds before querying it — the
/// statuses in use, the categories that exist. When the field is an array,
/// each element counts as a value. A filter narrows the documents considered.
///
/// The input is a request object. Every setting below except `connection` can
/// be left empty in the configuration and supplied by the request under the
/// same key; a setting that is filled in always wins, so the request cannot
/// override it. A request key this module does not know is an error, and an
/// input that is not an object simply triggers the query with the configured
/// settings.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `field`, `filter`
/// - Output `array`: The distinct values, in MongoDB Extended JSON
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `field`: Field to list the values of; dotted paths such as
///   `address.city` reach into nested objects
/// - `filter`: Query filter as JSON limiting which documents are considered
///
/// # Example
/// With `field` set to `status`, a collection of orders yields
/// `["cancelled", "paid", "shipped"]`.
#[modular_agent(
    title = "MongoDB Distinct",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    string_config(name = KEY_FIELD),
    text_config(name = KEY_FILTER),
)]
struct MongoDbDistinctModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbDistinctModule {
    fn new(ma: ModularAgent, id: String, spec: ModuleSpec) -> Result<Self> {
        Ok(Self {
            data: ModuleData::new(ma, id, spec),
        })
    }

    async fn process(&mut self, ctx: ModuleContext, _port: String, value: Value) -> Result<()> {
        let params = Params::new(
            self.configs()?,
            &value,
            &[KEY_DATABASE, KEY_COLLECTION, KEY_FIELD, KEY_FILTER],
        )?;
        let collection = collection(self, &params).await?;
        let field = params.string(KEY_FIELD)?.ok_or_else(|| {
            invalid(
                KEY_FIELD,
                "required: set the config or pass it in the request",
            )
        })?;
        let filter = params.document(KEY_FILTER)?.unwrap_or_default();

        let out = do_distinct(&collection, &field, filter).await?;
        self.output(ctx, PORT_ARRAY, out).await
    }
}

pub(crate) async fn do_distinct(
    collection: &Collection<Document>,
    field: &str,
    filter: Document,
) -> Result<Value> {
    let values = collection
        .distinct(field, filter)
        .await
        .map_err(|e| io_err("distinct", e))?;
    bson_to_value(Bson::Array(values))
}

#[cfg(test)]
mod tests {
    use bson::doc;
    use serde_json::json;

    use super::*;
    use crate::connection::test_support::test_collection;

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn lists_distinct_values() {
        let collection = test_collection("distinct").await;
        collection
            .insert_many([
                doc! {"status": "paid", "total": 10},
                doc! {"status": "shipped", "total": 20},
                doc! {"status": "paid", "total": 30},
            ])
            .await
            .unwrap();

        let all = do_distinct(&collection, "status", doc! {}).await.unwrap();
        assert_eq!(all.to_json(), json!(["paid", "shipped"]));

        let filtered = do_distinct(&collection, "status", doc! {"total": {"$gt": 15}})
            .await
            .unwrap();
        assert_eq!(filtered.to_json(), json!(["paid", "shipped"]));

        let narrow = do_distinct(&collection, "status", doc! {"total": {"$gt": 25}})
            .await
            .unwrap();
        assert_eq!(narrow.to_json(), json!(["paid"]));
        collection.drop().await.unwrap();
    }
}
