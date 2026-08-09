use serde_yaml::{Mapping, Value};

pub fn required_boolean(mapping: &Mapping, key: &str) -> Result<bool, &'static str> {
    match mapping.get(Value::String(key.to_owned())) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err("must declare x-mutation as a boolean"),
        None => Err("must declare x-mutation"),
    }
}
