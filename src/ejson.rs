//! Conversion between module values and BSON through MongoDB Extended JSON v2,
//! so `ObjectId`, dates and the other BSON-only types survive a round trip
//! through a patch: `{"$oid": ...}`, `{"$date": ...}`, `{"$numberDecimal": ...}`.

use bson::{Bson, Document};
use modular_agent_core::{Result, Value};

use crate::invalid;

/// Parses JSON text as Extended JSON, keeping object keys in written order —
/// MongoDB reads meaning into it (compound sorts, `$sort` stages).
pub(crate) fn text_to_bson(text: &str) -> serde_json::Result<Bson> {
    serde_json::from_str(text)
}

/// Converts an already-parsed value as Extended JSON; `name` is the request
/// key it came from. Key order is whatever the value carries: module objects
/// are unordered, so their keys arrive sorted.
pub(crate) fn json_to_bson(name: &str, json: serde_json::Value) -> Result<Bson> {
    Bson::try_from(json).map_err(|e| invalid(name, format!("not valid Extended JSON: {e}")))
}

pub(crate) fn into_document(name: &str, bson: Bson) -> Result<Document> {
    match bson {
        Bson::Document(doc) => Ok(doc),
        other => Err(invalid(
            name,
            format!("must be an object, got {:?}", other.element_type()),
        )),
    }
}

pub(crate) fn into_documents(name: &str, bson: Bson) -> Result<Vec<Document>> {
    let Bson::Array(items) = bson else {
        return Err(invalid(name, "must be an array of objects"));
    };
    items
        .into_iter()
        .map(|item| into_document(name, item))
        .collect()
}

/// Renders BSON as relaxed Extended JSON: numbers stay plain, BSON-only types
/// become their `$`-keyed wrappers.
pub(crate) fn bson_to_value(bson: Bson) -> Result<Value> {
    Value::from_json(bson.into_relaxed_extjson())
}

pub(crate) fn document_to_value(doc: Document) -> Result<Value> {
    bson_to_value(Bson::Document(doc))
}

pub(crate) fn documents_to_value(docs: Vec<Document>) -> Result<Value> {
    bson_to_value(Bson::Array(docs.into_iter().map(Bson::Document).collect()))
}

#[cfg(test)]
mod tests {
    use bson::{DateTime, doc, oid::ObjectId};
    use serde_json::json;

    use super::*;

    fn document(json: serde_json::Value) -> Result<Document> {
        into_document("filter", json_to_bson("filter", json)?)
    }

    #[test]
    fn extended_json_types_round_trip() {
        let oid = ObjectId::parse_str("665f1c2b9a3e4d5f6a7b8c9d").unwrap();
        let date = DateTime::parse_rfc3339_str("2026-11-29T09:00:00Z").unwrap();
        let original = doc! {
            "_id": oid,
            "name": "alice",
            "created_at": date,
            "price": "19.99".parse::<bson::Decimal128>().unwrap(),
            "big": 5_000_000_000_i64,
            "ratio": 0.5,
            "tags": ["a", "b"],
            "nested": { "ok": true, "none": Bson::Null },
        };

        let value = document_to_value(original.clone()).unwrap();
        assert_eq!(
            value.to_json(),
            json!({
                "_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"},
                "name": "alice",
                "created_at": {"$date": "2026-11-29T09:00:00Z"},
                "price": {"$numberDecimal": "19.99"},
                "big": 5_000_000_000_i64,
                "ratio": 0.5,
                "tags": ["a", "b"],
                "nested": {"ok": true, "none": null},
            })
        );

        let back = document(value.to_json()).unwrap();
        assert_eq!(back.get_object_id("_id").unwrap(), oid);
        assert_eq!(back.get_datetime("created_at").unwrap(), &date);
        assert_eq!(back.get("price"), original.get("price"));
        assert_eq!(back.get_i64("big").unwrap(), 5_000_000_000);
        assert_eq!(back.get_f64("ratio").unwrap(), 0.5);
        assert_eq!(
            back.get_document("nested").unwrap(),
            &doc! {"ok": true, "none": Bson::Null}
        );
    }

    #[test]
    fn query_operators_stay_documents() {
        let filter = document(json!({
            "created_at": {"$gte": {"$date": "2026-11-01T00:00:00Z"}},
            "name": {"$regex": "^a", "$options": "i"},
        }))
        .unwrap();

        let range = filter.get_document("created_at").unwrap();
        assert!(matches!(range.get("$gte"), Some(Bson::DateTime(_))));
        assert_eq!(
            filter.get_document("name").unwrap(),
            &doc! {"$regex": "^a", "$options": "i"}
        );
    }

    #[test]
    fn text_keeps_key_order_and_extended_types() {
        let bson =
            text_to_bson(r#"{"b": 1, "a": -1, "_id": {"$oid": "665f1c2b9a3e4d5f6a7b8c9d"}}"#)
                .unwrap();
        let doc = into_document("sort", bson).unwrap();

        assert_eq!(doc.keys().collect::<Vec<_>>(), ["b", "a", "_id"]);
        assert!(doc.get_object_id("_id").is_ok());
    }

    #[test]
    fn tensors_become_double_arrays() {
        let json = Value::tensor(vec![0.25, 0.5]).to_json();
        assert_eq!(
            json_to_bson("vector", json).unwrap(),
            Bson::Array(vec![Bson::Double(0.25), Bson::Double(0.5)])
        );
    }

    #[test]
    fn malformed_extended_json_is_rejected() {
        let err = document(json!({"_id": {"$oid": "nope"}})).unwrap_err();
        assert!(err.to_string().contains("'filter'"), "{err}");
        assert!(text_to_bson(r#"{"_id": {"$oid": "nope"}}"#).is_err());
    }

    #[test]
    fn non_objects_are_not_documents() {
        assert!(document(json!([1, 2])).is_err());
        assert!(into_documents("documents", bson::bson!({"a": 1})).is_err());
        assert!(into_documents("documents", bson::bson!([{"a": 1}, 2])).is_err());
        assert_eq!(
            into_documents("documents", bson::bson!([{"a": 1}])).unwrap(),
            vec![doc! {"a": 1}]
        );
    }
}
