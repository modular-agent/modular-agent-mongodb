use im::hashmap;
use modular_agent_core::{
    AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent, ModularAgent,
    async_trait, modular_agent,
};

use crate::{
    CATEGORY, CONFIG_COLLECTION, CONFIG_CONNECTION, CONFIG_DATABASE, CONFIG_FILTER, PORT_OBJECT,
    PORT_VALUE, build_filter, get_collection_from_config,
};

#[modular_agent(
    title = "MongoDB Delete One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
)]
pub struct MongoDbDeleteOneAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbDeleteOneAgent {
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
        let filter = build_filter(self, &value, CONFIG_FILTER)?;

        let result = collection
            .delete_one(filter)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB delete_one error: {}", e)))?;

        let output = AgentValue::object(hashmap! {
            "deleted_count".into() => AgentValue::integer(result.deleted_count as i64),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}

#[modular_agent(
    title = "MongoDB Delete Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
)]
pub struct MongoDbDeleteManyAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbDeleteManyAgent {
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
        let filter = build_filter(self, &value, CONFIG_FILTER)?;

        let result = collection
            .delete_many(filter)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB delete_many error: {}", e)))?;

        let output = AgentValue::object(hashmap! {
            "deleted_count".into() => AgentValue::integer(result.deleted_count as i64),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}
