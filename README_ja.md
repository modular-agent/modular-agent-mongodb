# MongoDB Agents for Modular Agent

Modular Agent用のMongoDBデータベースエージェント。

## データベース接続

`db`設定でMongoDB接続文字列を指定します：

| 形式                                | 説明                    |
|-------------------------------------|-------------------------|
| (空)                                | `mongodb://localhost:27017` |
| `localhost:27017`                   | ホストとポート          |
| `mongodb://user:pass@host/db`       | 標準MongoDB URI         |
| `mongodb+srv://user:pass@host/db`   | MongoDB Atlas (SRV)     |

### 例

```yaml
# ローカルMongoDB（デフォルトポート）
db: ""
db: "localhost"

# カスタムポート
db: "localhost:27018"

# 認証付き
db: "mongodb://user:password@localhost:27017"

# MongoDB Atlas
db: "mongodb+srv://user:password@cluster.mongodb.net"
```

## エージェント

### MongoDB Script

MongoDBに対して操作を実行します。

- **入力**: `value` - 入力データ（スクリプトで指定されていない場合、フィルタまたはドキュメントとして使用）
- **出力**: `table` - `headers`と`rows`を含むクエリ結果
- **設定**:
  - `db` - MongoDB接続文字列
  - `script` - JSON形式の操作指定

#### スクリプト形式

スクリプトはMongoDB操作を指定するJSONオブジェクトです：

```json
{
  "database": "mydb",
  "collection": "users",
  "operation": "find",
  "filter": {"status": "active"},
  "options": {"limit": 10, "sort": {"created_at": -1}}
}
```

#### サポートされる操作

| 操作           | 必須フィールド               | 説明                           |
|----------------|------------------------------|--------------------------------|
| `find`         | -                            | ドキュメントを検索             |
| `find_one`     | -                            | 単一ドキュメントを取得         |
| `insert_one`   | `document`                   | ドキュメントを挿入             |
| `insert_many`  | `documents`                  | 複数ドキュメントを挿入         |
| `update_one`   | `update`                     | 単一ドキュメントを更新         |
| `update_many`  | `update`                     | 複数ドキュメントを更新         |
| `delete_one`   | -                            | 単一ドキュメントを削除         |
| `delete_many`  | -                            | 複数ドキュメントを削除         |
| `aggregate`    | `pipeline`                   | 集計パイプラインを実行         |
| `count`        | -                            | ドキュメント数をカウント       |

#### スクリプトフィールド

| フィールド   | 型                | 説明                                     |
|--------------|-------------------|------------------------------------------|
| `database`   | string            | データベース名（必須）                   |
| `collection` | string            | コレクション名（必須）                   |
| `operation`  | string            | 操作名（必須）                           |
| `filter`     | object            | find/update/delete用のクエリフィルタ     |
| `document`   | object            | insert_one用のドキュメント               |
| `documents`  | array of objects  | insert_many用のドキュメント配列          |
| `update`     | object            | 更新ドキュメント（例: `{"$set": {...}}`）|
| `pipeline`   | array of objects  | 集計パイプラインステージ                 |
| `options`    | object            | 操作オプション（下記参照）               |

#### オプション

| オプション   | 型      | 説明                                     |
|--------------|---------|------------------------------------------|
| `limit`      | integer | 返却するドキュメントの最大数             |
| `skip`       | integer | スキップするドキュメント数               |
| `sort`       | object  | ソート指定（例: `{"name": 1}`）          |
| `projection` | object  | 含める/除外するフィールド                |
| `upsert`     | boolean | 見つからない場合に作成（update用）       |

#### 使用例

**ドキュメントの検索:**

```json
{
  "database": "shop",
  "collection": "products",
  "operation": "find",
  "filter": {"category": "electronics", "price": {"$lt": 1000}},
  "options": {"limit": 20, "sort": {"price": 1}}
}
```

**ドキュメントの挿入:**

```json
{
  "database": "shop",
  "collection": "products",
  "operation": "insert_one",
  "document": {"name": "Laptop", "price": 999, "category": "electronics"}
}
```

**ドキュメントの更新:**

```json
{
  "database": "shop",
  "collection": "products",
  "operation": "update_many",
  "filter": {"category": "electronics"},
  "update": {"$set": {"on_sale": true}}
}
```

**集計:**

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

テーブル結果から`rows`配列を抽出します。

- **入力**: `table`
- **出力**: `array`

### Row

テーブル結果からインデックスで指定した単一行を抽出します。

- **入力**: `table`
- **出力**: `array`
- **設定**:
  - `index` - 行インデックス（0始まり）

### Select

テーブル結果から特定のカラムを選択します。

- **入力**: `table`
- **出力**: `array`
- **設定**:
  - `cols` - カンマ区切りのカラム名
