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
    title = "MongoDB Count",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
)]
pub struct MongoDbCountAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbCountAgent {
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

        let count = collection
            .count_documents(filter)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB count error: {}", e)))?;

        let result = AgentValue::object(hashmap! {
            "count".into() => AgentValue::integer(count as i64),
        });

        self.output(ctx, PORT_OBJECT, result).await
    }
}
