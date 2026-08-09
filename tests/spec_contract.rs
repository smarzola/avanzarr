#[path = "../build/contract.rs"]
mod contract;

use serde_yaml::{Mapping, Value};

#[test]
fn every_operation_has_an_explicit_boolean_mutation_classification() {
    let document: Value =
        serde_yaml::from_str(include_str!("../docs/avanza-api.openapi.yaml")).unwrap();
    let paths = document.get("paths").and_then(Value::as_mapping).unwrap();
    let mut operation_count = 0;
    let mut mutation_count = 0;
    for path_item in paths.values().filter_map(Value::as_mapping) {
        for method in ["get", "post", "put", "delete", "patch"] {
            let Some(operation) = path_item.get(method).and_then(Value::as_mapping) else {
                continue;
            };
            operation_count += 1;
            mutation_count +=
                usize::from(contract::required_boolean(operation, "x-mutation").unwrap());
        }
    }
    assert_eq!(operation_count, 72);
    assert_eq!(mutation_count, 16);
}

#[test]
fn missing_null_and_non_boolean_classifications_fail() {
    let missing = Mapping::new();
    assert!(contract::required_boolean(&missing, "x-mutation").is_err());

    for value in [
        Value::Null,
        Value::String("true".into()),
        Value::Number(1.into()),
    ] {
        let mapping = Mapping::from_iter([(Value::String("x-mutation".into()), value)]);
        assert!(contract::required_boolean(&mapping, "x-mutation").is_err());
    }
}
