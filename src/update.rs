use im::hashmap;
use modular_agent_core::{
    Agent, AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent,
    ModularAgent, async_trait, modular_agent,
};
use mongodb::options::UpdateOptions;

use crate::{
    CATEGORY, CONFIG_COLLECTION, CONFIG_CONNECTION, CONFIG_DATABASE, CONFIG_FILTER, PORT_OBJECT,
    PORT_VALUE, build_filter, get_collection_from_config, parse_optional_document,
};

static CONFIG_UPDATE: &str = "update";
static CONFIG_UPSERT: &str = "upsert";

#[modular_agent(
    title = "MongoDB Update One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
    text_config(name = CONFIG_UPDATE),
    boolean_config(name = CONFIG_UPSERT),
)]
pub struct MongoDbUpdateOneAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbUpdateOneAgent {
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

        let update = parse_optional_document(self, CONFIG_UPDATE)?
            .ok_or_else(|| AgentError::InvalidValue("update_one requires 'update' config".into()))?;

        let config = self.configs()?;
        let mut options = UpdateOptions::default();
        if config.get_bool_or_default(CONFIG_UPSERT) {
            options.upsert = Some(true);
        }

        let result = collection
            .update_one(filter, update)
            .with_options(options)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB update_one error: {}", e)))?;

        let output = AgentValue::object(hashmap! {
            "matched_count".into() => AgentValue::integer(result.matched_count as i64),
            "modified_count".into() => AgentValue::integer(result.modified_count as i64),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}

#[modular_agent(
    title = "MongoDB Update Many",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
    text_config(name = CONFIG_UPDATE),
    boolean_config(name = CONFIG_UPSERT),
)]
pub struct MongoDbUpdateManyAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbUpdateManyAgent {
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

        let update = parse_optional_document(self, CONFIG_UPDATE)?
            .ok_or_else(|| AgentError::InvalidValue("update_many requires 'update' config".into()))?;

        let config = self.configs()?;
        let mut options = UpdateOptions::default();
        if config.get_bool_or_default(CONFIG_UPSERT) {
            options.upsert = Some(true);
        }

        let result = collection
            .update_many(filter, update)
            .with_options(options)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB update_many error: {}", e)))?;

        let output = AgentValue::object(hashmap! {
            "matched_count".into() => AgentValue::integer(result.matched_count as i64),
            "modified_count".into() => AgentValue::integer(result.modified_count as i64),
        });

        self.output(ctx, PORT_OBJECT, output).await
    }
}
