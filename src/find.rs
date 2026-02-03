use modular_agent_core::{
    Agent, AgentContext, AgentData, AgentError, AgentOutput, AgentSpec, AgentValue, AsAgent,
    ModularAgent, async_trait, modular_agent,
};
use mongodb::options::{FindOneOptions, FindOptions};

use crate::{
    CATEGORY, CONFIG_COLLECTION, CONFIG_CONNECTION, CONFIG_DATABASE, CONFIG_FILTER, PORT_ARRAY,
    PORT_OBJECT, PORT_VALUE, build_filter, collect_cursor, document_to_agent_value,
    documents_to_array, get_collection_from_config, parse_optional_document,
};

static CONFIG_LIMIT: &str = "limit";
static CONFIG_SKIP: &str = "skip";
static CONFIG_SORT: &str = "sort";
static CONFIG_PROJECTION: &str = "projection";

#[modular_agent(
    title = "MongoDB Find",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_ARRAY],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
    integer_config(name = CONFIG_LIMIT),
    integer_config(name = CONFIG_SKIP),
    text_config(name = CONFIG_SORT),
    text_config(name = CONFIG_PROJECTION),
)]
pub struct MongoDbFindAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbFindAgent {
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

        // Build find options
        let config = self.configs()?;
        let mut options = FindOptions::default();

        let limit = config.get_integer_or_default(CONFIG_LIMIT);
        if limit > 0 {
            options.limit = Some(limit);
        }

        let skip = config.get_integer_or_default(CONFIG_SKIP);
        if skip > 0 {
            options.skip = Some(skip as u64);
        }

        if let Some(sort) = parse_optional_document(self, CONFIG_SORT)? {
            options.sort = Some(sort);
        }

        if let Some(projection) = parse_optional_document(self, CONFIG_PROJECTION)? {
            options.projection = Some(projection);
        }

        // Execute find
        let mut cursor = collection
            .find(filter)
            .with_options(options)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB find error: {}", e)))?;

        let docs = collect_cursor(&mut cursor).await?;
        let result = documents_to_array(docs);

        self.output(ctx, PORT_ARRAY, result).await
    }
}

#[modular_agent(
    title = "MongoDB Find One",
    category = CATEGORY,
    inputs = [PORT_VALUE],
    outputs = [PORT_OBJECT],
    string_config(name = CONFIG_CONNECTION),
    string_config(name = CONFIG_DATABASE),
    string_config(name = CONFIG_COLLECTION),
    text_config(name = CONFIG_FILTER),
    integer_config(name = CONFIG_SKIP),
    text_config(name = CONFIG_SORT),
    text_config(name = CONFIG_PROJECTION),
)]
pub struct MongoDbFindOneAgent {
    data: AgentData,
}

#[async_trait]
impl AsAgent for MongoDbFindOneAgent {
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

        // Build find_one options
        let config = self.configs()?;
        let mut options = FindOneOptions::default();

        let skip = config.get_integer_or_default(CONFIG_SKIP);
        if skip > 0 {
            options.skip = Some(skip as u64);
        }

        if let Some(sort) = parse_optional_document(self, CONFIG_SORT)? {
            options.sort = Some(sort);
        }

        if let Some(projection) = parse_optional_document(self, CONFIG_PROJECTION)? {
            options.projection = Some(projection);
        }

        // Execute find_one
        let result = collection
            .find_one(filter)
            .with_options(options)
            .await
            .map_err(|e| AgentError::IoError(format!("MongoDB find_one error: {}", e)))?;

        let output = match result {
            Some(doc) => document_to_agent_value(&doc),
            None => AgentValue::unit(),
        };

        self.output(ctx, PORT_OBJECT, output).await
    }
}
