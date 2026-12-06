use std::time::Duration;

use bson::Document;
use modular_agent_core::{ModularAgent, Module, Resource, ResourceOptions, Result};
use mongodb::{Client, Collection, Database};

use crate::find::MongoDbFindModule;
use crate::params::Params;
use crate::{CONFIG_CONNECTION, KEY_COLLECTION, KEY_DATABASE, invalid, io_err};

pub(crate) static GLOBAL_URI: &str = "mongodb_uri";
pub(crate) static GLOBAL_DATABASE: &str = "mongodb_database";

static ENV_URI: &str = "MONGODB_URI";
static DEFAULT_URI: &str = "mongodb://localhost:27017";

/// How long a client outlives its last user: a module takes it only to get
/// a database handle.
const CLIENT_IDLE: Duration = Duration::from_secs(60);

/// The client for `uri`, shared by the modules that use it. A `Client` owns a
/// connection pool, so one per URI is all a process needs.
async fn get_client(ma: &ModularAgent, uri: &str) -> Result<Resource<Client>> {
    ma.resource_with(
        uri.to_string(),
        ResourceOptions::new().idle(CLIENT_IDLE),
        || async {
            Client::with_uri_str(uri)
                .await
                .map_err(|e| io_err("connection", e))
        },
    )
    .await
}

/// Expands the shorthand forms into a MongoDB URI.
/// - `mongodb://...` or `mongodb+srv://...` -> as-is
/// - `host:port` -> `mongodb://host:port`
/// - `host` -> `mongodb://host:27017`
fn normalize_uri(connection: &str) -> String {
    if connection.starts_with("mongodb://") || connection.starts_with("mongodb+srv://") {
        return connection.to_string();
    }
    if connection.contains(':') {
        return format!("mongodb://{connection}");
    }
    format!("mongodb://{connection}:27017")
}

/// Picks the first non-empty candidate, most specific first.
fn resolve_uri(candidates: [Option<&str>; 3]) -> String {
    candidates
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|candidate| !candidate.is_empty())
        .map_or_else(|| DEFAULT_URI.to_string(), normalize_uri)
}

pub(crate) async fn database<T: Module>(module: &T, params: &Params<'_>) -> Result<Database> {
    // The package-wide defaults are declared once, on the Find module.
    let globals = module.ma().get_global_configs(MongoDbFindModule::DEF_NAME);
    let global = |key: &str| {
        globals
            .as_ref()
            .map(|configs| configs.get_string_or_default(key))
    };

    let uri = resolve_uri([
        Some(&module.configs()?.get_string_or_default(CONFIG_CONNECTION)),
        global(GLOBAL_URI).as_deref(),
        std::env::var(ENV_URI).ok().as_deref(),
    ]);
    let client = get_client(module.ma(), &uri).await?;

    if let Some(name) = params.string(KEY_DATABASE)? {
        return Ok(client.database(&name));
    }
    if let Some(name) = global(GLOBAL_DATABASE).filter(|name| !name.trim().is_empty()) {
        return Ok(client.database(&name));
    }
    client.default_database().ok_or_else(|| {
        invalid(
            KEY_DATABASE,
            "required: set the config, pass it in the request, set the default database \
             in the module settings, or name one in the connection URI",
        )
    })
}

pub(crate) async fn collection<T: Module>(
    module: &T,
    params: &Params<'_>,
) -> Result<Collection<Document>> {
    let name = params.string(KEY_COLLECTION)?.ok_or_else(|| {
        invalid(
            KEY_COLLECTION,
            "required: set the config or pass it in the request",
        )
    })?;
    Ok(database(module, params).await?.collection(&name))
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// A fresh collection on the server named by `MONGODB_TEST_URI`
    /// (localhost when unset), for the `#[ignore]`d integration tests. The
    /// collection name embeds the process id so concurrent runs do not collide.
    pub(crate) async fn test_collection(name: &str) -> Collection<Document> {
        let collection = test_database()
            .await
            .collection(&format!("{name}_{}", std::process::id()));
        collection.drop().await.unwrap();
        collection
    }

    pub(crate) async fn test_database() -> Database {
        let uri = std::env::var("MONGODB_TEST_URI").unwrap_or_else(|_| DEFAULT_URI.to_string());
        // Not the shared client: each test has its own runtime, and a client
        // stops working once the runtime that created it shuts down.
        Client::with_uri_str(&uri)
            .await
            .unwrap()
            .database("modular_agent_mongodb_test")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand_connections_become_uris() {
        assert_eq!(normalize_uri("localhost"), "mongodb://localhost:27017");
        assert_eq!(
            normalize_uri("db.example.com:27018"),
            "mongodb://db.example.com:27018"
        );
        assert_eq!(
            normalize_uri("mongodb://user:pw@host:27017/app"),
            "mongodb://user:pw@host:27017/app"
        );
        assert_eq!(
            normalize_uri("mongodb+srv://user:pw@cluster.example.net"),
            "mongodb+srv://user:pw@cluster.example.net"
        );
    }

    #[test]
    fn the_most_specific_connection_wins() {
        assert_eq!(
            resolve_uri([Some("module-host"), Some("global-host"), Some("env-host")]),
            "mongodb://module-host:27017"
        );
        assert_eq!(
            resolve_uri([Some("  "), Some("global-host:1"), Some("env-host")]),
            "mongodb://global-host:1"
        );
        assert_eq!(
            resolve_uri([Some(""), None, Some("mongodb://env-host")]),
            "mongodb://env-host"
        );
        assert_eq!(resolve_uri([Some(""), Some(""), None]), DEFAULT_URI);
    }
}
