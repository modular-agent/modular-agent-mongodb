use bson::Document;
use im::hashmap;
use modular_agent_core::{
    AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent, ModularAgent,
    async_trait, modular_agent,
};

use crate::{
    CATEGORY, CONFIG_COLLECTION, CONFIG_CONNECTION, CONFIG_DATABASE, PORT_OBJECT, PORT_VALUE,
    agent_value_to_document, bson_to_agent_value, get_collection_from_config,
};

#[modular_agent(
    title = "MongoDB Insert One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
)]
pub struct MongoDbInsertOneAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbInsertOneAgent {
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
        let collection = get_collection_from_config(self).await?;

        if matches!(value, AgentValue::Unit) {
            return Err(AgentError::InvalidValue(
                "insert_one requires a document as input".into(),
            ));
        }

        let doc = agent_value_to_document(&value)?;

        let result = collection
            .insert_one(doc)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB insert_one error: {}", e)))?;

        let output = AgentValue::object(hashmap! {
            "inserted_id".into() => bson_to_agent_value(&result.inserted_id),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}

#[modular_agent(
    title = "MongoDB Insert Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
)]
pub struct MongoDbInsertManyAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbInsertManyAgent {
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
        let collection = get_collection_from_config(self).await?;

        let arr = value
            .as_array()
            .ok_or_else(|| AgentError::InvalidValue("insert_many requires an array as input".into()))?;

        let docs: Result<Vec<Document>, AgentError> =
            arr.iter().map(agent_value_to_document).collect();
        let docs = docs?;

        let result = collection
            .insert_many(docs)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB insert_many error: {}", e)))?;

        let inserted_ids: im::Vector<AgentValue> = result
            .inserted_ids
            .values()
            .map(bson_to_agent_value)
            .collect();

        let output = AgentValue::object(hashmap! {
            "inserted_count".into() => AgentValue::integer(inserted_ids.len() as i64),
            "inserted_ids".into() => AgentValue::array(inserted_ids),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}
