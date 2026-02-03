use bson::Document;
use modular_agent_core::{
    Agent, AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent,
    ModularAgent, async_trait, modular_agent,
};

use crate::{
    CATEGORY, CONFIG_COLLECTION, CONFIG_CONNECTION, CONFIG_DATABASE, PORT_ARRAY, PORT_VALUE,
    agent_value_to_document, collect_cursor, documents_to_array, get_collection_from_config,
};

static CONFIG_PIPELINE: &str = "pipeline";

#[modular_agent(
    title = "MongoDB Aggregate",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_PIPELINE),
)]
pub struct MongoDbAggregateAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbAggregateAgent {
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

        // Get pipeline from config or input value
        let pipeline = self.build_pipeline(&value)?;

        let mut cursor = collection
            .aggregate(pipeline)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB aggregate error: {}", e)))?;

        let docs = collect_cursor(&mut cursor).await?;
        let result = documents_to_array(docs);

        self.output(ctx, PORT_ARRAY, result).await
    }
}

impl MongoDbAggregateAgent {
    fn build_pipeline(&self, value: &AgentValue) -> Result<Vec<Document>, AgentError> {
        let config = self.configs()?;
        let pipeline_json = config.get_string_or_default(CONFIG_PIPELINE);

        // If config has pipeline, use it
        if !pipeline_json.trim().is_empty() {
            return serde_json::from_str(&pipeline_json)
                .map_err(|e| AgentError::InvalidValue(format!("Invalid pipeline JSON: {}", e)));
        }

        // Otherwise, try to use input value as pipeline
        if let Some(arr) = value.as_array() {
            let pipeline: Result<Vec<Document>, AgentError> =
                arr.iter().map(agent_value_to_document).collect();
            return pipeline;
        }

        Err(AgentError::InvalidValue(
            "aggregate requires 'pipeline' config or array input".into(),
        ))
    }
}
