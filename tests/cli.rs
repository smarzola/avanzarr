use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn cli() -> Command {
    assert_cmd::cargo::cargo_bin_cmd!("avanzarr")
}

fn json_output(arguments: &[&str]) -> Value {
    let output = cli()
        .args(arguments)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&output).unwrap()
}

#[test]
fn top_level_help_exposes_the_documented_surface() {
    cli()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("capabilities"))
        .stdout(predicate::str::contains("auth"))
        .stdout(predicate::str::contains("api"))
        .stdout(predicate::str::contains("completions"));
}

#[test]
fn capabilities_report_the_compiled_feature_boundary() {
    let capabilities = json_output(&["capabilities"]);
    let expected_count = if cfg!(feature = "write") { 64 } else { 48 };
    let expected_mutations = if cfg!(feature = "write") { 16 } else { 0 };
    assert_eq!(capabilities["operationCount"], expected_count);
    assert_eq!(capabilities["mutationCount"], expected_mutations);
    assert_eq!(
        capabilities["buildMode"],
        if cfg!(feature = "write") {
            "read-write"
        } else {
            "read-only"
        }
    );
}

#[test]
fn list_and_describe_are_machine_readable() {
    let operations = json_output(&["api", "list"]);
    assert_eq!(
        operations.as_array().unwrap().len(),
        if cfg!(feature = "write") { 64 } else { 48 }
    );
    let stock = json_output(&["api", "describe", "getStock"]);
    assert_eq!(stock["method"], "GET");
    assert_eq!(stock["parameters"][0]["name"], "orderbookId");
}

#[test]
fn mutation_discovery_matches_the_compiled_feature() {
    let mut command = cli();
    command.args(["api", "describe", "placeOrder"]);
    if cfg!(feature = "write") {
        command
            .assert()
            .success()
            .stdout(predicate::str::contains("\"mutation\": true"));
    } else {
        command
            .assert()
            .failure()
            .stderr(predicate::str::contains("not available in this build"));
    }
}

#[test]
fn invalid_call_fails_before_any_network_request() {
    cli()
        .args(["api", "call", "searchInstruments"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires a JSON body"));
}

#[test]
fn shell_completion_generation_is_available() {
    cli()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("_avanzarr"));
}
