use bson::Document;
use futures_util::TryStreamExt;
use modular_agent_core::{
    AsModule, ModularAgent, Module, ModuleContext, ModuleData, ModuleOutput, ModuleSpec, Result,
    Value, async_trait, modular_agent,
};
use mongodb::Collection;

use crate::connection::collection;
use crate::ejson::documents_to_value;
use crate::params::Params;
use crate::{
    CATEGORY, CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, PORT_ARRAY, PORT_VALUE, invalid,
    io_err,
};

static KEY_PIPELINE: &str = "pipeline";
static CONFIG_ALLOW_WRITE: &str = "allow_write";

/// Runs an aggregation pipeline on a MongoDB collection.
///
/// The pipeline is a JSON array of stages such as `$match`, `$group`, `$sort`,
/// `$lookup` and `$sample`. Stage contents use MongoDB Extended JSON
/// (`{"$oid": "..."}`, `{"$date": "..."}`), and so do the emitted documents.
///
/// A pipeline can also write: `$out` and `$merge` store its result in a
/// collection. Those stages are refused unless `allow_write` is on, so the
/// module is safe to hand to an LLM as a read-only tool by default.
///
/// The input is a request object. Every setting below except `connection` and
/// `allow_write` can be left empty in the configuration and supplied by the
/// request under the same key; a setting that is filled in always wins, so the
/// request cannot override it. A request key this module does not know is an
/// error, and an input that is not an object simply triggers the configured
/// pipeline.
///
/// Objects in a request do not keep their key order. Where order matters —
/// a `$sort` over several fields — write the pipeline in the configuration or
/// pass it in the request as JSON text.
///
/// # Ports
/// - Input `value`: Request object with any of `database`, `collection`,
///   `pipeline`
/// - Output `array`: Documents produced by the pipeline (empty when it ends
///   in `$out` or `$merge`)
///
/// # Configuration
/// - `connection`: MongoDB URI, `host` or `host:port` (default: the global
///   `MongoDB URI` set on MongoDB Find, then the `MONGODB_URI` environment
///   variable, then `mongodb://localhost:27017`)
/// - `database`: Database name (default: the global `Default Database`, then
///   the database named in the URI)
/// - `collection`: Collection name
/// - `pipeline`: Aggregation pipeline as a JSON array of stages
/// - `allow_write`: Permit the `$out` and `$merge` stages (default: false)
///
/// # Example
/// The pipeline
/// `[{"$match": {"status": "paid"}}, {"$group": {"_id": "$customer", "total": {"$sum": "$amount"}}}]`
/// returns one document per customer with the sum of their paid orders.
#[modular_agent(
    title = "MongoDB Aggregate",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = KEY_DATABASE),
    string_config(name = KEY_COLLECTION),
    text_config(name = KEY_PIPELINE),
    boolean_config(name = CONFIG_ALLOW_WRITE, default = false),
)]
struct MongoDbAggregateModule {
    data: ModuleData,
}

#[async_trait]
impl AsModule for MongoDbAggregateModule {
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
            &[KEY_DATABASE, KEY_COLLECTION, KEY_PIPELINE],
        )?;
        let collection = collection(self, &params).await?;
        let pipeline = params.documents(KEY_PIPELINE)?.ok_or_else(|| {
            invalid(
                KEY_PIPELINE,
                "required: set the config or pass it in the request",
            )
        })?;
        if !configs.get_bool_or(CONFIG_ALLOW_WRITE, false) {
            check_read_only(&pipeline)?;
        }

        let out = do_aggregate(&collection, pipeline).await?;
        self.output(ctx, PORT_ARRAY, out).await
    }
}

/// Refuses the stages that write. `$out` and `$merge` are only valid as the
/// last top-level stage — MongoDB rejects them inside `$lookup`, `$facet` or
/// `$unionWith` sub-pipelines — so the top level is all there is to check.
fn check_read_only(pipeline: &[Document]) -> Result<()> {
    match pipeline
        .iter()
        .flat_map(Document::keys)
        .find(|stage| *stage == "$out" || *stage == "$merge")
    {
        Some(stage) => Err(invalid(
            KEY_PIPELINE,
            format!("the {stage} stage writes to the database and is not allowed here"),
        )),
        None => Ok(()),
    }
}

pub(crate) async fn do_aggregate(
    collection: &Collection<Document>,
    pipeline: Vec<Document>,
) -> Result<Value> {
    let cursor = collection
        .aggregate(pipeline)
        .await
        .map_err(|e| io_err("aggregate", e))?;
    let docs: Vec<Document> = cursor
        .try_collect()
        .await
        .map_err(|e| io_err("aggregate", e))?;
    documents_to_value(docs)
}

#[cfg(test)]
mod tests {
    use bson::doc;
    use serde_json::json;

    use super::*;
    use crate::connection::test_support::test_collection;

    #[test]
    fn writing_stages_are_refused() {
        let read = [
            doc! {"$match": {"a": 1}},
            doc! {"$lookup": {"from": "other", "pipeline": [{"$match": {"b": 1}}], "as": "o"}},
        ];
        assert!(check_read_only(&read).is_ok());

        for stage in ["$out", "$merge"] {
            let write = [doc! {"$match": {"a": 1}}, doc! {stage: "target"}];
            let err = check_read_only(&write).unwrap_err().to_string();
            assert!(err.contains(stage), "{err}");
        }
    }

    #[tokio::test]
    #[ignore = "needs a MongoDB server (MONGODB_TEST_URI, default localhost)"]
    async fn groups_and_sums() {
        let collection = test_collection("aggregate").await;
        collection
            .insert_many([
                doc! {"customer": "a", "amount": 10, "status": "paid"},
                doc! {"customer": "a", "amount": 5, "status": "paid"},
                doc! {"customer": "b", "amount": 7, "status": "paid"},
                doc! {"customer": "b", "amount": 100, "status": "cancelled"},
            ])
            .await
            .unwrap();

        let out = do_aggregate(
            &collection,
            vec![
                doc! {"$match": {"status": "paid"}},
                doc! {"$group": {"_id": "$customer", "total": {"$sum": "$amount"}}},
                doc! {"$sort": {"_id": 1}},
            ],
        )
        .await
        .unwrap();

        assert_eq!(
            out.to_json(),
            json!([{"_id": "a", "total": 15}, {"_id": "b", "total": 7}])
        );
        collection.drop().await.unwrap();
    }
}
