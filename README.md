# MongoDB Modules for Modular Agent

Modules for [MongoDB](https://www.mongodb.com/) — queries, aggregation, writes, and schema exploration — built so a patch can pin what must not change and let an upstream module or an LLM tool call supply the rest.

## Features

Read:

- **MongoDB Find** — Finds the documents that match a filter, with sort, projection, limit and skip.
- **MongoDB Find One** — Finds the first matching document; emits unit when there is none.
- **MongoDB Count** — Counts the documents that match a filter.
- **MongoDB Distinct** — Lists the distinct values a field takes across a collection.
- **MongoDB Aggregate** — Runs an aggregation pipeline; refuses the writing stages `$out` / `$merge` unless allowed.
- **MongoDB List Collections** — Lists the collections in a database.

Write:

- **MongoDB Insert One** — Inserts one document and reports its id.
- **MongoDB Insert Many** — Inserts several documents and reports their ids in order.
- **MongoDB Update One** — Applies update operators to the first matching document.
- **MongoDB Update Many** — Applies update operators to every matching document.
- **MongoDB Replace One** — Replaces a whole document, by default the one with the replacement's `_id`.
- **MongoDB Delete One** — Deletes the first matching document.
- **MongoDB Delete Many** — Deletes every matching document.

## Installation

Clone this repository into the modular-agent monorepo's `custom_modules/` directory:

```sh
cd modular-agent/custom_modules
git clone https://github.com/modular-agent/modular-agent-mongodb.git
```

Then select it in ma-config, which wires it into the desktop and/or CLI app:

```sh
cargo run --manifest-path tools/ma-config/Cargo.toml -- desktop
cargo run --manifest-path tools/ma-config/Cargo.toml -- cli
```

## Requests

Every module takes a **request object** on its `value` input. The rule is the same everywhere:

- A setting left empty in the configuration is read from the request under the same key.
- A setting that is filled in always wins — the request cannot override it.
- A request key the module does not know is an error. (A bare filter passed as the request is caught this way instead of silently matching everything.)
- An input that is not an object carries no parameters and just triggers the module with its configured settings.
- JSON settings (`filter`, `update`, `pipeline`, …) may arrive in the request as a structure or as JSON text.

`connection` and the safety switches (`upsert`, `allow_empty_filter`, `allow_write`) are configuration-only.

This makes a module usable two ways. Configure everything and trigger it:

```yaml
# MongoDB Find
database: shop
collection: orders
filter: '{"status": "paid"}'
limit: 20
```

Or leave settings open and let the request fill them — for instance wired directly to the `tool_in` output of a Custom Tool, so an LLM chooses the collection and filter while `database` and `limit` stay pinned:

```yaml
# MongoDB Find
database: shop
limit: 20
```

```json
{"collection": "orders", "filter": {"status": "paid"}}
```

When a module fails — a malformed filter, a refused write, a server error — the error is emitted on its `err` port. Routing that back to the tool result lets the LLM read the message and retry.

## Extended JSON

Documents go in and come out as [MongoDB Extended JSON](https://www.mongodb.com/docs/manual/reference/mongodb-extended-json/) (relaxed form), the notation `mongoexport` and Compass use. Plain JSON values are themselves; BSON-only types are wrapped:

| BSON type  | JSON form                                |
| ---------- | ---------------------------------------- |
| ObjectId   | `{"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}`   |
| Date       | `{"$date": "2026-11-29T09:00:00Z"}`      |
| Decimal128 | `{"$numberDecimal": "19.99"}`            |
| Binary     | `{"$binary": {"base64": "...", "subType": "00"}}` |

Because input and output use the same notation, results round-trip:

- The `_id` from MongoDB Find works unchanged as a filter: `{"filter": {"_id": {"$oid": "..."}}}`.
- A document from MongoDB Find One can be edited and passed to MongoDB Replace One as `replacement`.
- Dates compare as dates: `{"created_at": {"$gte": {"$date": "2026-11-01T00:00:00Z"}}}`.

Two limits of the notation:

- Integers are stored as the narrowest type that holds them, so a 64-bit integer that fits in 32 bits comes back from a round trip as a 32-bit one.
- Objects in a request do not keep their key order. Where order matters — a compound `sort`, a `$sort` stage over several fields — write the setting in the configuration, pass it as JSON text, or for `sort` use an array of single-key objects: `[{"status": 1}, {"created_at": -1}]`.

## Database Connection

`connection` is resolved in this order:

1. the module's `connection` config
2. the global `MongoDB URI` (Settings → Modules → MongoDB Find)
3. the `MONGODB_URI` environment variable
4. `mongodb://localhost:27017`

| Format                              | Meaning                    |
| ----------------------------------- | -------------------------- |
| `mongodb://user:pass@host:27017/db` | Standard MongoDB URI       |
| `mongodb+srv://user:pass@host/db`   | MongoDB Atlas (SRV)        |
| `host:port`                         | `mongodb://host:port`      |
| `host`                              | `mongodb://host:27017`     |

`database` is resolved from the module's config, then the request, then the global `Default Database`, then the database named in the URI.

The request can never choose the connection. To give an LLM read-only access for real, connect with a database user that has only the `read` role — the modules separate reading from writing, but the server is what enforces it.

## Common Configuration

Shared by every module (MongoDB List Collections has no `collection`):

| Config       | Type   | Default | Description |
| ------------ | ------ | ------- | ----------- |
| `connection` | string | ""      | -           |
| `database`   | string | ""      | -           |
| `collection` | string | ""      | -           |

The tables below list only what each module adds.

## Read Modules

### MongoDB Find

| Config       | Type    | Default | Description |
| ------------ | ------- | ------- | ----------- |
| `filter`     | text    | ""      | -           |
| `sort`       | text    | ""      | -           |
| `projection` | text    | ""      | -           |
| `limit`      | integer | 0       | 0: no limit |
| `skip`       | integer | 0       | -           |

Global configuration, used by all MongoDB modules:

| Config             | Type     | Default | Description |
| ------------------ | -------- | ------- | ----------- |
| `mongodb_uri`      | password | ""      | MongoDB URI |
| `mongodb_database` | string   | ""      | Default Database |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`, `sort`, `projection`, `limit`, `skip`
- **Output**: `array` — matching documents

Without a filter every document matches.

### MongoDB Find One

| Config       | Type    | Default | Description |
| ------------ | ------- | ------- | ----------- |
| `filter`     | text    | ""      | -           |
| `sort`       | text    | ""      | -           |
| `projection` | text    | ""      | -           |
| `skip`       | integer | 0       | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`, `sort`, `projection`, `skip`
- **Output**: `object` — the matching document, or unit when there is none

### MongoDB Count

| Config   | Type | Default | Description |
| -------- | ---- | ------- | ----------- |
| `filter` | text | ""      | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`
- **Output**: `object` — `{"count": n}`

### MongoDB Distinct

| Config   | Type   | Default | Description |
| -------- | ------ | ------- | ----------- |
| `field`  | string | ""      | -           |
| `filter` | text   | ""      | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `field`, `filter`
- **Output**: `array` — the distinct values of `field`

`field` may be a dotted path (`address.city`). For an array field, each element counts as a value.

### MongoDB Aggregate

| Config        | Type    | Default | Description |
| ------------- | ------- | ------- | ----------- |
| `pipeline`    | text    | ""      | -           |
| `allow_write` | boolean | false   | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `pipeline`
- **Output**: `array` — documents produced by the pipeline

`pipeline` is a JSON array of stages. A pipeline containing `$out` or `$merge` writes to the database and is refused unless `allow_write` is on.

```json
[
  {"$match": {"status": "paid"}},
  {"$group": {"_id": "$customer", "total": {"$sum": "$amount"}}},
  {"$sort": {"total": -1}}
]
```

### MongoDB List Collections

No configuration beyond `connection` and `database`.

- **Input**: `value` — request object, optionally with `database`
- **Output**: `array` — one `{"name": ..., "type": ...}` per collection, sorted by name; `type` is `collection`, `view` or `timeseries`

To explore an unfamiliar database, list its collections, then look at a few documents with MongoDB Find (`limit: 5`) and at the values of interesting fields with MongoDB Distinct.

## Write Modules

Every write that takes a filter requires one, and refuses an empty `{}`: a write must say which documents it targets.

### MongoDB Insert One

No configuration beyond the common three.

- **Input**: `value` — request object with `document`, optionally `database` and `collection`
- **Output**: `object` — `{"inserted_id": ...}`

```json
{"document": {"name": "alice", "joined": {"$date": "2026-11-29T00:00:00Z"}}}
```

### MongoDB Insert Many

No configuration beyond the common three.

- **Input**: `value` — request object with `documents` (a non-empty array), optionally `database` and `collection`
- **Output**: `object` — `{"inserted_count": n, "inserted_ids": [...]}`, ids in input order

Documents are inserted in order; the first failure stops the insert, leaving the earlier ones in place.

### MongoDB Update One

| Config   | Type    | Default | Description |
| -------- | ------- | ------- | ----------- |
| `filter` | text    | ""      | -           |
| `update` | text    | ""      | -           |
| `upsert` | boolean | false   | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`, `update`
- **Output**: `object` — `{"matched_count": n, "modified_count": n}`, plus `upserted_id` when a document was inserted

`update` is a document of update operators, or an array of aggregation stages.

```json
{
  "filter": {"_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}},
  "update": {"$set": {"status": "shipped"}, "$inc": {"version": 1}}
}
```

### MongoDB Update Many

| Config               | Type    | Default | Description |
| -------------------- | ------- | ------- | ----------- |
| `filter`             | text    | ""      | -           |
| `update`             | text    | ""      | -           |
| `upsert`             | boolean | false   | -           |
| `allow_empty_filter` | boolean | false   | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`, `update`
- **Output**: `object` — `{"matched_count": n, "modified_count": n}`, plus `upserted_id` when a document was inserted

With `allow_empty_filter` on, the filter `{}` is accepted and updates every document. A filter must still be given.

### MongoDB Replace One

| Config   | Type    | Default | Description |
| -------- | ------- | ------- | ----------- |
| `filter` | text    | ""      | -           |
| `upsert` | boolean | false   | -           |

- **Input**: `value` — request object with `replacement`, optionally `database`, `collection` and `filter`
- **Output**: `object` — `{"matched_count": n, "modified_count": n}`, plus `upserted_id` when the replacement was inserted

The replacement is the complete new document; fields it does not mention are removed. Without a filter, the document with the replacement's `_id` is replaced — so the output of MongoDB Find One, edited, can be passed straight back as `replacement`.

### MongoDB Delete One

| Config   | Type | Default | Description |
| -------- | ---- | ------- | ----------- |
| `filter` | text | ""      | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`
- **Output**: `object` — `{"deleted_count": 0 or 1}`

### MongoDB Delete Many

| Config               | Type    | Default | Description |
| -------------------- | ------- | ------- | ----------- |
| `filter`             | text    | ""      | -           |
| `allow_empty_filter` | boolean | false   | -           |

- **Input**: `value` — request object with any of `database`, `collection`, `filter`
- **Output**: `object` — `{"deleted_count": n}`

With `allow_empty_filter` on, the filter `{}` is accepted and deletes every document. A filter must still be given.

## Environment Variables

| Variable      | Purpose |
| ------------- | ------- |
| `MONGODB_URI` | Connection used when neither the module's `connection` nor the global `MongoDB URI` is set |

## Architecture

Clients are shared, keyed by connection URI, and released a minute after their last use. A MongoDB client owns its connection pool, so every module pointing at the same server shares one pool.

## Testing

```sh
# No server needed
cargo test -p modular-agent-mongodb

# Against a real server (MONGODB_TEST_URI, default mongodb://localhost:27017)
docker run -d --rm -p 27017:27017 mongo
cargo test -p modular-agent-mongodb -- --ignored
```

The server tests use the database `modular_agent_mongodb_test` and drop the collections they create.

## Key Dependencies

- [mongodb](https://crates.io/crates/mongodb) — official MongoDB driver
- [bson](https://crates.io/crates/bson) — BSON types and Extended JSON conversion

## License

Apache-2.0 OR MIT
