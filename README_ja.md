# MongoDB Modules for Modular Agent

[MongoDB](https://www.mongodb.com/) 用のモジュール群です。検索・集計・書き込み・スキーマ探索を提供します。変えてはいけない項目はパッチ側で固定し、残りを上流のモジュールや LLM のツール呼び出しから渡せるように設計しています。

## 機能

読み取り:

- **MongoDB Find** — filter に一致するドキュメントを検索（sort / projection / limit / skip 対応）
- **MongoDB Find One** — 最初に一致した 1 件を取得。無ければ unit を出力
- **MongoDB Count** — filter に一致するドキュメント数を数える
- **MongoDB Distinct** — コレクション内でフィールドが取る値を列挙
- **MongoDB Aggregate** — 集計パイプラインを実行。書き込みステージ `$out` / `$merge` は許可しない限り拒否
- **MongoDB List Collections** — データベース内のコレクションを一覧

書き込み:

- **MongoDB Insert One** — 1 件挿入し、その id を返す
- **MongoDB Insert Many** — 複数件挿入し、id を入力順に返す
- **MongoDB Update One** — 最初に一致した 1 件に更新演算子を適用
- **MongoDB Update Many** — 一致した全件に更新演算子を適用
- **MongoDB Replace One** — ドキュメント全体を置換。既定では replacement の `_id` を持つドキュメントが対象
- **MongoDB Delete One** — 最初に一致した 1 件を削除
- **MongoDB Delete Many** — 一致した全件を削除

## インストール

modular-agent モノレポの `custom_modules/` にこのリポジトリを clone します。

```sh
cd modular-agent/custom_modules
git clone https://github.com/modular-agent/modular-agent-mongodb.git
```

続いて ma-config で選択すると、デスクトップアプリや CLI に組み込まれます。

```sh
cargo run --manifest-path tools/ma-config/Cargo.toml -- desktop
cargo run --manifest-path tools/ma-config/Cargo.toml -- cli
```

## リクエスト

すべてのモジュールは `value` 入力で**リクエストオブジェクト**を受け取ります。規則は全モジュール共通です。

- config が空の項目は、リクエストの同名キーから読みます。
- config に値が入っている項目は常に config が勝ちます。リクエストからは上書きできません。
- モジュールが知らないキーがリクエストにあればエラーです（素の filter をそのまま渡した場合、全件一致として黙って実行されるのではなく、ここで検出されます）。
- オブジェクト以外の入力はパラメータを持たず、config の設定のままモジュールを起動するトリガになります。
- JSON の項目（`filter`、`update`、`pipeline` など）は、リクエストでは構造でも JSON 文字列でも渡せます。

`connection` と安全スイッチ（`upsert`、`allow_empty_filter`、`allow_write`）は config 専用です。

このため、モジュールは 2 通りに使えます。すべて config に書いてトリガするか:

```yaml
# MongoDB Find
database: shop
collection: orders
filter: '{"status": "paid"}'
limit: 20
```

項目を空けておいてリクエストで埋めるかです。たとえば Custom Tool の `tool_in` 出力を直結すれば、`database` と `limit` は固定したまま、コレクションと filter を LLM に選ばせられます。

```yaml
# MongoDB Find
database: shop
limit: 20
```

```json
{"collection": "orders", "filter": {"status": "paid"}}
```

モジュールが失敗したとき（filter の書式誤り、拒否された書き込み、サーバエラーなど）は、エラーが `err` ポートに出力されます。これをツールの結果に戻せば、LLM がメッセージを読んで再試行できます。

## Extended JSON

ドキュメントの入出力は [MongoDB Extended JSON](https://www.mongodb.com/docs/manual/reference/mongodb-extended-json/)（relaxed 形式）です。`mongoexport` や Compass と同じ記法で、通常の JSON 値はそのまま、BSON 固有の型はラップされます。

| BSON 型    | JSON での形                              |
| ---------- | ---------------------------------------- |
| ObjectId   | `{"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}`   |
| Date       | `{"$date": "2026-11-29T09:00:00Z"}`      |
| Decimal128 | `{"$numberDecimal": "19.99"}`            |
| Binary     | `{"$binary": {"base64": "...", "subType": "00"}}` |

入力と出力が同じ記法なので、結果をそのまま次の操作に渡せます。

- MongoDB Find が返した `_id` は、そのまま filter に使えます: `{"filter": {"_id": {"$oid": "..."}}}`
- MongoDB Find One の結果を編集して、MongoDB Replace One の `replacement` に渡せます。
- 日付は日付として比較できます: `{"created_at": {"$gte": {"$date": "2026-11-01T00:00:00Z"}}}`

この記法には制約が 2 つあります。

- 整数は収まる最小の型で保存されます。32 ビットに収まる 64 ビット整数は、往復すると 32 ビット整数になります。
- リクエスト内のオブジェクトはキーの順序を保持しません。順序に意味がある場合（複数キーの `sort`、複数フィールドの `$sort` ステージ）は、config に書くか、JSON 文字列で渡してください。`sort` は単一キーのオブジェクトの配列でも指定できます: `[{"status": 1}, {"created_at": -1}]`

## データベース接続

`connection` は次の順に解決されます。

1. モジュールの `connection` config
2. グローバル設定の `MongoDB URI`（Settings → Modules → MongoDB Find）
3. 環境変数 `MONGODB_URI`
4. `mongodb://localhost:27017`

| 形式                                | 意味                       |
| ----------------------------------- | -------------------------- |
| `mongodb://user:pass@host:27017/db` | 標準の MongoDB URI         |
| `mongodb+srv://user:pass@host/db`   | MongoDB Atlas (SRV)        |
| `host:port`                         | `mongodb://host:port`      |
| `host`                              | `mongodb://host:27017`     |

`database` は、モジュールの config、リクエスト、グローバル設定の `Default Database`、URI に書かれたデータベースの順に解決されます。

リクエストから接続先を選ぶことはできません。LLM に確実に読み取り専用でアクセスさせるには、`read` ロールだけを持つデータベースユーザーで接続してください。モジュールは読み取りと書き込みを分けていますが、強制するのはサーバ側です。

## 共通の設定

全モジュール共通です（MongoDB List Collections には `collection` がありません）。

| Config       | 型     | 既定値 | 説明 |
| ------------ | ------ | ------ | ---- |
| `connection` | string | ""     | -    |
| `database`   | string | ""     | -    |
| `collection` | string | ""     | -    |

以下の表は、各モジュールが追加する項目だけを載せています。

## 読み取りモジュール

### MongoDB Find

| Config       | 型      | 既定値 | 説明        |
| ------------ | ------- | ------ | ----------- |
| `filter`     | text    | ""     | -           |
| `sort`       | text    | ""     | -           |
| `projection` | text    | ""     | -           |
| `limit`      | integer | 0      | 0: no limit |
| `skip`       | integer | 0      | -           |

グローバル設定（全 MongoDB モジュールが参照）:

| Config             | 型       | 既定値 | 説明             |
| ------------------ | -------- | ------ | ---------------- |
| `mongodb_uri`      | password | ""     | MongoDB URI      |
| `mongodb_database` | string   | ""     | Default Database |

- **入力**: `value` — `database`、`collection`、`filter`、`sort`、`projection`、`limit`、`skip` のいずれかを持つリクエストオブジェクト
- **出力**: `array` — 一致したドキュメント

filter が無ければ全件が一致します。

### MongoDB Find One

| Config       | 型      | 既定値 | 説明 |
| ------------ | ------- | ------ | ---- |
| `filter`     | text    | ""     | -    |
| `sort`       | text    | ""     | -    |
| `projection` | text    | ""     | -    |
| `skip`       | integer | 0      | -    |

- **入力**: `value` — `database`、`collection`、`filter`、`sort`、`projection`、`skip` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — 一致したドキュメント。無ければ unit

### MongoDB Count

| Config   | 型   | 既定値 | 説明 |
| -------- | ---- | ------ | ---- |
| `filter` | text | ""     | -    |

- **入力**: `value` — `database`、`collection`、`filter` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — `{"count": n}`

### MongoDB Distinct

| Config   | 型     | 既定値 | 説明 |
| -------- | ------ | ------ | ---- |
| `field`  | string | ""     | -    |
| `filter` | text   | ""     | -    |

- **入力**: `value` — `database`、`collection`、`field`、`filter` のいずれかを持つリクエストオブジェクト
- **出力**: `array` — `field` が取る値の一覧

`field` にはドット区切りのパス（`address.city`）も指定できます。配列のフィールドでは、各要素が 1 つの値として数えられます。

### MongoDB Aggregate

| Config        | 型      | 既定値 | 説明 |
| ------------- | ------- | ------ | ---- |
| `pipeline`    | text    | ""     | -    |
| `allow_write` | boolean | false  | -    |

- **入力**: `value` — `database`、`collection`、`pipeline` のいずれかを持つリクエストオブジェクト
- **出力**: `array` — パイプラインが生成したドキュメント

`pipeline` はステージの JSON 配列です。`$out` または `$merge` を含むパイプラインはデータベースに書き込むため、`allow_write` がオンでない限り拒否されます。

```json
[
  {"$match": {"status": "paid"}},
  {"$group": {"_id": "$customer", "total": {"$sum": "$amount"}}},
  {"$sort": {"total": -1}}
]
```

### MongoDB List Collections

`connection` と `database` 以外の設定はありません。

- **入力**: `value` — リクエストオブジェクト（`database` は任意）
- **出力**: `array` — コレクションごとに `{"name": ..., "type": ...}`。名前順で、`type` は `collection`、`view`、`timeseries` のいずれか

未知のデータベースを調べるときは、まずコレクションを一覧し、MongoDB Find（`limit: 5`）で数件のドキュメントを見て、気になるフィールドの値を MongoDB Distinct で確認します。

## 書き込みモジュール

filter を取る書き込みは、すべて filter が必須で、空の `{}` も拒否します。書き込みは対象を明示しなければなりません。

### MongoDB Insert One

共通の 3 項目以外の設定はありません。

- **入力**: `value` — `document` を持つリクエストオブジェクト（`database` と `collection` は任意）
- **出力**: `object` — `{"inserted_id": ...}`

```json
{"document": {"name": "alice", "joined": {"$date": "2026-11-29T00:00:00Z"}}}
```

### MongoDB Insert Many

共通の 3 項目以外の設定はありません。

- **入力**: `value` — `documents`（空でない配列）を持つリクエストオブジェクト（`database` と `collection` は任意）
- **出力**: `object` — `{"inserted_count": n, "inserted_ids": [...]}`。id は入力順

ドキュメントは順に挿入され、最初の失敗で止まります。それまでに挿入した分は残ります。

### MongoDB Update One

| Config   | 型      | 既定値 | 説明 |
| -------- | ------- | ------ | ---- |
| `filter` | text    | ""     | -    |
| `update` | text    | ""     | -    |
| `upsert` | boolean | false  | -    |

- **入力**: `value` — `database`、`collection`、`filter`、`update` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — `{"matched_count": n, "modified_count": n}`。ドキュメントを挿入した場合は `upserted_id` も付く

`update` は更新演算子のドキュメント、または集計ステージの配列です。

```json
{
  "filter": {"_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}},
  "update": {"$set": {"status": "shipped"}, "$inc": {"version": 1}}
}
```

### MongoDB Update Many

| Config               | 型      | 既定値 | 説明 |
| -------------------- | ------- | ------ | ---- |
| `filter`             | text    | ""     | -    |
| `update`             | text    | ""     | -    |
| `upsert`             | boolean | false  | -    |
| `allow_empty_filter` | boolean | false  | -    |

- **入力**: `value` — `database`、`collection`、`filter`、`update` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — `{"matched_count": n, "modified_count": n}`。ドキュメントを挿入した場合は `upserted_id` も付く

`allow_empty_filter` をオンにすると、filter `{}` を受け付けて全件を更新します。その場合も filter の指定自体は必要です。

### MongoDB Replace One

| Config   | 型      | 既定値 | 説明 |
| -------- | ------- | ------ | ---- |
| `filter` | text    | ""     | -    |
| `upsert` | boolean | false  | -    |

- **入力**: `value` — `replacement` を持つリクエストオブジェクト（`database`、`collection`、`filter` は任意）
- **出力**: `object` — `{"matched_count": n, "modified_count": n}`。replacement を挿入した場合は `upserted_id` も付く

replacement は新しいドキュメントの全体で、そこに書かれていないフィールドは削除されます。filter が無ければ、replacement の `_id` を持つドキュメントが置換されます。したがって、MongoDB Find One の出力を編集して、そのまま `replacement` として渡せます。

### MongoDB Delete One

| Config   | 型   | 既定値 | 説明 |
| -------- | ---- | ------ | ---- |
| `filter` | text | ""     | -    |

- **入力**: `value` — `database`、`collection`、`filter` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — `{"deleted_count": 0 または 1}`

### MongoDB Delete Many

| Config               | 型      | 既定値 | 説明 |
| -------------------- | ------- | ------ | ---- |
| `filter`             | text    | ""     | -    |
| `allow_empty_filter` | boolean | false  | -    |

- **入力**: `value` — `database`、`collection`、`filter` のいずれかを持つリクエストオブジェクト
- **出力**: `object` — `{"deleted_count": n}`

`allow_empty_filter` をオンにすると、filter `{}` を受け付けて全件を削除します。その場合も filter の指定自体は必要です。

## 環境変数

| 変数          | 用途 |
| ------------- | ---- |
| `MONGODB_URI` | モジュールの `connection` もグローバル設定の `MongoDB URI` も未設定のときに使う接続先 |

## アーキテクチャ

クライアントは接続 URI をキーに共有され、最後に使われてから 1 分後に解放されます。MongoDB のクライアントは自身のコネクションプールを持つので、同じサーバを指すモジュールはすべて 1 つのプールを共有します。

## テスト

```sh
# サーバ不要
cargo test -p modular-agent-mongodb

# 実サーバに対して（MONGODB_TEST_URI、既定は mongodb://localhost:27017）
docker run -d --rm -p 27017:27017 mongo
cargo test -p modular-agent-mongodb -- --ignored
```

サーバを使うテストはデータベース `modular_agent_mongodb_test` を使い、作成したコレクションは削除します。

## 主な依存クレート

- [mongodb](https://crates.io/crates/mongodb) — 公式 MongoDB ドライバ
- [bson](https://crates.io/crates/bson) — BSON 型と Extended JSON 変換

## ライセンス

Apache-2.0 OR MIT
