# CLAUDE.md

See root CLAUDE.md for common module development patterns.

## Overview

MongoDB modules for Modular Agent: queries, aggregation, writes, and schema exploration.
The design target is the "Database Agent" use case — an LLM driving the database through
tools, with reads and writes separated — so the modules take their parameters from a
request object and never let that request override what the patch pinned.

## Modules

Category: `DB/MongoDB`. Every module has one input port `value` (the request object) and
one output port.

| Module | Request keys | Output |
| ------ | ------------ | ------ |
| MongoDbFindModule | `filter`, `sort`, `projection`, `limit`, `skip` | `array` |
| MongoDbFindOneModule | `filter`, `sort`, `projection`, `skip` | `object` (unit when not found) |
| MongoDbCountModule | `filter` | `object` `{count}` |
| MongoDbDistinctModule | `field`, `filter` | `array` |
| MongoDbAggregateModule | `pipeline` | `array` |
| MongoDbListCollectionsModule | — | `array` of `{name, type}` |
| MongoDbInsertOneModule | `document` | `object` `{inserted_id}` |
| MongoDbInsertManyModule | `documents` | `object` `{inserted_count, inserted_ids}` |
| MongoDbUpdateOneModule / MongoDbUpdateManyModule | `filter`, `update` | `object` `{matched_count, modified_count, upserted_id?}` |
| MongoDbReplaceOneModule | `filter`, `replacement` | same as update |
| MongoDbDeleteOneModule / MongoDbDeleteManyModule | `filter` | `object` `{deleted_count}` |

All also accept `database`, and all but List Collections accept `collection`.

## Request Resolution (`params.rs`)

`Params` wraps the module's configs and the input value. One rule for every parameter:

- config non-empty (string/text non-blank, integer non-zero) → the config, always
- otherwise the request key of the same name
- otherwise unset

Consequences worth keeping:

- **A set config pins the value.** This is the safety story: an LLM-supplied request cannot
  change a pinned collection, filter, or limit. Do not add "request overrides config" paths.
- **Unknown request keys are an error.** Otherwise a bare filter passed as the request
  would read as "no filter" and match everything. Each module lists its keys in
  `Params::new`.
- **A non-object input is only a trigger.**
- `connection` and the boolean switches (`upsert`, `allow_empty_filter`, `allow_write`)
  are config-only and never read from the request.
- `document`, `documents` and `replacement` have no config; they exist only as request keys.
- JSON parameters accept a structure or JSON text in the request (LLM tool calls often
  stringify nested arguments).

## Extended JSON (`ejson.rs`)

Input and output both use MongoDB Extended JSON v2, so BSON-only types round-trip.

- Text (configs, string request values): `serde_json::from_str::<Bson>` — bson's serde
  visitor understands `$oid`, `$date`, … and keeps keys in written order.
- Structured request values: `Value::to_json()` → `Bson::try_from(serde_json::Value)`.
  `Value::Object` is unordered and `to_json` sorts keys, so **key order is lost on this
  path**. That is why `sort` also accepts an array of single-key objects, and why the docs
  tell users to put multi-key `$sort` stages in a config or pass them as text.
- Output: `Bson::into_relaxed_extjson()` → `Value::from_json`.

Do not enable serde_json's `preserve_order` to fix ordering: cargo feature unification
would change map ordering for the whole workspace, and `Value::Object` would still be
unordered.

Relaxed Extended JSON does not record integer width; a round trip stores an Int64 that
fits in 32 bits as Int32.

## Guards

- Write filters (`Params::write_filter`): a missing filter is always an error; an empty
  `{}` is an error unless the module's `allow_empty_filter` config is on (Update Many and
  Delete Many only).
- Replace One without a filter targets `{_id: replacement._id}`; an explicit empty filter
  is refused.
- Aggregate refuses `$out` / `$merge` unless `allow_write` is on. Only top-level stages
  are checked — MongoDB itself rejects those stages inside sub-pipelines.

These are conveniences against accidents, not access control. Real read-only access is a
database user with the `read` role.

## Connection (`connection.rs`)

- URI: module `connection` config → global `mongodb_uri` → env `MONGODB_URI` →
  `mongodb://localhost:27017`. `host` and `host:port` shorthands are expanded.
- Database: module config → request → global `mongodb_database` → the URI's default
  database → error.
- The two global configs are declared once, on `MongoDbFindModule`, and read by every
  module through `ma.get_global_configs(MongoDbFindModule::DEF_NAME)` (same pattern as
  `SlackPostModule`). That is why the struct is `pub(crate)` while the others are private.
- The `Client` is a core resource (`ModularAgent::resource_with`) keyed by URI and
  released 60 s after its last use. A `Client` owns its pool, and a database or
  collection handle keeps a reference of its own to it.

## Errors

- Request or parameter problems → `Error::InvalidValue`, built with `invalid(subject,
  reason)`. `InvalidValue` renders as "Invalid {0} value", hence the
  `'filter' (must not be empty: …)` shape.
- Unparseable JSON in a config → `Error::InvalidConfig`.
- Driver and server errors → `Error::IoError("MongoDB <op> error: …")` via `io_err`.

Core emits a failed `process` on the module's `err` port as `Value::Error`; in a tool flow
that is what lets the LLM see the message and retry.

## Testing

Each operation is a `pub(crate) async fn do_*` taking a `Collection<Document>` (or
`Database`), so tests drive it without a module runtime.

```bash
cargo test -p modular-agent-mongodb                # pure tests, no server
docker run -d --rm -p 27017:27017 mongo
cargo test -p modular-agent-mongodb -- --ignored   # against MONGODB_TEST_URI (default localhost)
```

Server tests are `#[ignore]`d — MongoDB has no in-memory mode. They use the database
`modular_agent_mongodb_test`, a collection name unique per test and process, and a fresh
`Client` per test: each `#[tokio::test]` has its own runtime, and a client dies with the
runtime that created it, so the shared cache must not be used there.

## Deferred

Planned, not omissions:

- **Schema inference** — a module that samples documents and summarizes field paths,
  types and frequency
- **Find One And Update** — atomic claim/counter patterns
- **Bulk Write**
- **Change streams** — a source module emitting change events (needs a replica set)
- **Index management** — list/create indexes
