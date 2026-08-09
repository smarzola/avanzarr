use std::{collections::BTreeSet, env, fs, path::PathBuf};

use serde_yaml::{Mapping, Value};

#[path = "build/contract.rs"]
mod contract;

const SPEC_PATH: &str = "docs/avanza-api.openapi.yaml";
const METHODS: &[&str] = &["get", "post", "put", "delete", "patch"];

fn main() {
    println!("cargo:rerun-if-changed={SPEC_PATH}");
    let source = fs::read_to_string(SPEC_PATH).expect("read OpenAPI specification");
    let document: Value = serde_yaml::from_str(&source).expect("parse OpenAPI specification");
    let root = document
        .as_mapping()
        .expect("OpenAPI root must be an object");
    let paths = mapping(root, "paths");
    let components = mapping(root, "components");
    let component_parameters = mapping(components, "parameters");

    let mut read_operations = Vec::new();
    let mut write_operations = Vec::new();
    let mut operation_ids = BTreeSet::new();

    for (path_value, path_item_value) in paths {
        let path = path_value.as_str().expect("path key must be a string");
        let path_item = path_item_value
            .as_mapping()
            .expect("path item must be an object");
        for method in METHODS {
            let Some(operation_value) = path_item.get(Value::String((*method).into())) else {
                continue;
            };
            let operation = operation_value
                .as_mapping()
                .expect("operation must be an object");
            let (id, mutation, rendered) = render_operation(
                root,
                path_item,
                component_parameters,
                path,
                method,
                operation,
            );
            assert!(
                operation_ids.insert(id.clone()),
                "duplicate operationId {id}"
            );
            if mutation {
                write_operations.push(rendered);
            } else {
                read_operations.push(rendered);
            }
        }
    }

    assert_eq!(
        read_operations.len() + write_operations.len(),
        72,
        "unexpected OpenAPI operation count"
    );
    assert_eq!(write_operations.len(), 16, "unexpected mutation count");
    let rendered = format!(
        "// Generated from {SPEC_PATH}; do not edit.\n\
         pub const SOURCE_OPERATION_COUNT: usize = 72;\n\
         pub const SOURCE_MUTATION_COUNT: usize = 16;\n\
         pub static READ_OPERATIONS: &[Operation] = &[\n    {}\n];\n\
         #[cfg(feature = \"write\")]\n\
         pub static WRITE_OPERATIONS: &[Operation] = &[\n    {}\n];\n",
        read_operations.join(",\n    "),
        write_operations.join(",\n    ")
    );
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"))
        .join("operations_generated.rs");
    fs::write(output, rendered).expect("write generated operation registry");
}

fn render_operation(
    root: &Mapping,
    path_item: &Mapping,
    component_parameters: &Mapping,
    path: &str,
    method: &str,
    operation: &Mapping,
) -> (String, bool, String) {
    let id = string(operation, "operationId");
    let tag = sequence(operation, "tags")
        .first()
        .and_then(Value::as_str)
        .expect("operation must have a tag");
    let mutation = contract::required_boolean(operation, "x-mutation")
        .unwrap_or_else(|reason| panic!("operation {id} {reason}"));
    validate_mutation_classification(id, method, tag, mutation);
    let access = operation_access(root, operation, tag);
    let parameters = operation_parameters(path_item, operation, component_parameters);
    let body = operation.get(Value::String("requestBody".into())).map_or(
        "BodySupport::None",
        |request_body| {
            if request_body
                .as_mapping()
                .and_then(|body| boolean(body, "required"))
                .unwrap_or(false)
            {
                "BodySupport::Required"
            } else {
                "BodySupport::Optional"
            }
        },
    );
    let streaming = string_opt(operation, "x-streaming") == Some("server-sent-events");
    let evidence = string_opt(operation, "x-evidence").unwrap_or("unknown");
    let availability = string_opt(operation, "x-availability").unwrap_or("observed");
    let rendered = format!(
        r"Operation {{
            id: {id:?},
            method: Method::{method_variant},
            path: {path:?},
            summary: {summary:?},
            tag: {tag:?},
            access: {access},
            mutation: {mutation},
            body: {body},
            streaming: {streaming},
            evidence: {evidence:?},
            availability: {availability:?},
            parameters: &[
                {parameters}
            ],
        }}",
        method_variant = method_variant(method),
        summary = string(operation, "summary"),
    );
    (id.to_owned(), mutation, rendered)
}

fn operation_access(root: &Mapping, operation: &Mapping, tag: &str) -> &'static str {
    let security = operation
        .get(Value::String("security".into()))
        .or_else(|| root.get(Value::String("security".into())));
    if tag == "Authentication" {
        "Access::Authentication"
    } else if security.is_some_and(|value| value.as_sequence().is_some_and(Vec::is_empty)) {
        "Access::Public"
    } else {
        "Access::Authenticated"
    }
}

fn operation_parameters(
    path_item: &Mapping,
    operation: &Mapping,
    component_parameters: &Mapping,
) -> String {
    let path_parameters = path_item
        .get(Value::String("parameters".into()))
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten();
    let operation_parameters = operation
        .get(Value::String("parameters".into()))
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten();
    path_parameters
        .chain(operation_parameters)
        .map(|value| resolve_parameter(value, component_parameters))
        .map(render_parameter)
        .collect::<Vec<_>>()
        .join(",\n                ")
}

fn mapping<'a>(mapping: &'a Mapping, key: &str) -> &'a Mapping {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_mapping)
        .unwrap_or_else(|| panic!("{key} must be an object"))
}

fn sequence<'a>(mapping: &'a Mapping, key: &str) -> &'a Vec<Value> {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_sequence)
        .unwrap_or_else(|| panic!("{key} must be an array"))
}

fn string<'a>(mapping: &'a Mapping, key: &str) -> &'a str {
    string_opt(mapping, key).unwrap_or_else(|| panic!("{key} must be a string"))
}

fn string_opt<'a>(mapping: &'a Mapping, key: &str) -> Option<&'a str> {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_str)
}

fn boolean(mapping: &Mapping, key: &str) -> Option<bool> {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_bool)
}

fn validate_mutation_classification(id: &str, method: &str, tag: &str, mutation: bool) {
    if method == "get" || tag == "Authentication" {
        assert!(
            !mutation,
            "GET and authentication operations cannot be mutations: {id}"
        );
    }
}

fn resolve_parameter<'a>(value: &'a Value, components: &'a Mapping) -> &'a Mapping {
    let mapping = value.as_mapping().expect("parameter must be an object");
    let Some(reference) = string_opt(mapping, "$ref") else {
        return mapping;
    };
    let prefix = "#/components/parameters/";
    let name = reference
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("unsupported parameter reference {reference}"));
    components
        .get(Value::String(name.into()))
        .and_then(Value::as_mapping)
        .unwrap_or_else(|| panic!("unresolved parameter reference {reference}"))
}

fn render_parameter(parameter: &Mapping) -> String {
    let location = match string(parameter, "in") {
        "path" => "ParameterLocation::Path",
        "query" => "ParameterLocation::Query",
        "header" => "ParameterLocation::Header",
        other => panic!("unsupported parameter location {other}"),
    };
    let required = boolean(parameter, "required").unwrap_or(false);
    let repeated = parameter
        .get(Value::String("schema".into()))
        .and_then(Value::as_mapping)
        .and_then(|schema| string_opt(schema, "type"))
        == Some("array");
    let constant = parameter
        .get(Value::String("schema".into()))
        .and_then(Value::as_mapping)
        .and_then(|schema| schema.get(Value::String("const".into())))
        .map(render_scalar);
    format!(
        "Parameter {{ name: {:?}, location: {location}, required: {required}, repeated: {repeated}, constant: {} }}",
        string(parameter, "name"),
        constant.map_or_else(|| "None".to_owned(), |value| format!("Some({value:?})")),
    )
}

fn render_scalar(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        _ => panic!("parameter const must be scalar"),
    }
}

fn method_variant(method: &str) -> &'static str {
    match method {
        "get" => "Get",
        "post" => "Post",
        "put" => "Put",
        "delete" => "Delete",
        "patch" => "Patch",
        _ => panic!("unsupported HTTP method {method}"),
    }
}
