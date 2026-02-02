# MongoDB Agents for Modular Agent

MongoDB-based database agents for Modular Agent.

## Database Connection

The `db` configuration specifies the MongoDB connection string:

| Format                              | Description           |
|-------------------------------------|-----------------------|
| (empty)                             | `mongodb://localhost:27017` |
| `localhost:27017`                   | Host and port         |
| `mongodb://user:pass@host/db`       | Standard MongoDB URI  |
| `mongodb+srv://user:pass@host/db`   | MongoDB Atlas (SRV)   |

### Examples

```yaml
# Local MongoDB (default port)
db: ""
db: "localhost"

# Custom port
db: "localhost:27018"

# With authentication
db: "mongodb://user:password@localhost:27017"

# MongoDB Atlas
db: "mongodb+srv://user:password@cluster.mongodb.net"
```

## Agents

### MongoDB Script

Executes MongoDB operations against the database.

- **Inputs**: `value` - Input data (used as filter or document if not specified in script)
- **Outputs**: `table` - Query results with `headers` and `rows`
- **Config**:
  - `db` - MongoDB connection string
  - `script` - JSON operation specification

#### Script Format

The script is a JSON object specifying the MongoDB operation:

```json
{
  "database": "mydb",
  "collection": "users",
  "operation": "find",
  "filter": {"status": "active"},
  "options": {"limit": 10, "sort": {"created_at": -1}}
}
```

#### Supported Operations

| Operation      | Required Fields              | Description                    |
|----------------|------------------------------|--------------------------------|
| `find`         | -                            | Find documents                 |
| `find_one`     | -                            | Find a single document         |
| `insert_one`   | `document`                   | Insert a document              |
| `insert_many`  | `documents`                  | Insert multiple documents      |
| `update_one`   | `update`                     | Update a single document       |
| `update_many`  | `update`                     | Update multiple documents      |
| `delete_one`   | -                            | Delete a single document       |
| `delete_many`  | -                            | Delete multiple documents      |
| `aggregate`    | `pipeline`                   | Run aggregation pipeline       |
| `count`        | -                            | Count documents                |

#### Script Fields

| Field        | Type              | Description                              |
|--------------|-------------------|------------------------------------------|
| `database`   | string            | Database name (required)                 |
| `collection` | string            | Collection name (required)               |
| `operation`  | string            | Operation name (required)                |
| `filter`     | object            | Query filter for find/update/delete      |
| `document`   | object            | Document for insert_one                  |
| `documents`  | array of objects  | Documents for insert_many                |
| `update`     | object            | Update document (e.g., `{"$set": {...}}`) |
| `pipeline`   | array of objects  | Aggregation pipeline stages              |
| `options`    | object            | Operation options (see below)            |

#### Options

| Option       | Type    | Description                              |
|--------------|---------|------------------------------------------|
| `limit`      | integer | Maximum number of documents to return    |
| `skip`       | integer | Number of documents to skip              |
| `sort`       | object  | Sort specification (e.g., `{"name": 1}`) |
| `projection` | object  | Fields to include/exclude                |
| `upsert`     | boolean | Create document if not found (update)    |

#### Examples

**Find documents:**
```json
{
  "database": "shop",
  "collection": "products",
  "operation": "find",
  "filter": {"category": "electronics", "price": {"$lt": 1000}},
  "options": {"limit": 20, "sort": {"price": 1}}
}
```

**Insert a document:**
```json
{
  "database": "shop",
  "collection": "products",
  "operation": "insert_one",
  "document": {"name": "Laptop", "price": 999, "category": "electronics"}
}
```

**Update documents:**
```json
{
  "database": "shop",
  "collection": "products",
  "operation": "update_many",
  "filter": {"category": "electronics"},
  "update": {"$set": {"on_sale": true}}
}
```

**Aggregation:**
```json
{
  "database": "shop",
  "collection": "orders",
  "operation": "aggregate",
  "pipeline": [
    {"$match": {"status": "completed"}},
    {"$group": {"_id": "$customer_id", "total": {"$sum": "$amount"}}},
    {"$sort": {"total": -1}}
  ]
}
```

### Rows

Extracts the `rows` array from a table result.

- **Inputs**: `table`
- **Outputs**: `array`

### Row

Extracts a single row by index from a table result.

- **Inputs**: `table`
- **Outputs**: `array`
- **Config**:
  - `index` - Row index (0-based)

### Select

Selects specific columns from a table result.

- **Inputs**: `table`
- **Outputs**: `array`
- **Config**:
  - `cols` - Comma-separated column names
