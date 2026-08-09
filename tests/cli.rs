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
fn top_level_help_exposes_human_tasks_and_no_generic_api() {
    cli()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("overview"))
        .stdout(predicate::str::contains("positions"))
        .stdout(predicate::str::contains("orders"))
        .stdout(predicate::str::contains("watchlists"))
        .stdout(predicate::str::contains("auth"))
        .stdout(predicate::str::contains("completions"))
        .stdout(predicate::str::contains("api call").not())
        .stdout(predicate::str::contains("OpenAPI operation").not());
}

#[test]
fn capabilities_use_the_versioned_cli_envelope() {
    let envelope = json_output(&["--json", "capabilities"]);
    assert_eq!(envelope["schema_version"], 1);
    assert_eq!(envelope["kind"], "capabilities");
    assert_eq!(envelope["experimental"], false);
    assert_eq!(
        envelope["source"]["build_mode"],
        if cfg!(feature = "write") {
            "read-write"
        } else {
            "read-only"
        }
    );
    assert_eq!(
        envelope["source"]["write_command_count"],
        if cfg!(feature = "write") { 16 } else { 0 }
    );
    assert!(envelope["source"].get("operationCount").is_none());
}

#[test]
fn domain_inputs_are_validated_before_network_or_credentials() {
    cli()
        .args([
            "transactions",
            "list",
            "--from",
            "2026-02-30",
            "--to",
            "2026-03-01",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("date day is outside"));

    cli()
        .args([
            "orders",
            "preview",
            "--account",
            "ISK",
            "--instrument",
            "VOLV-B",
            "--side",
            "buy",
            "--price",
            "0",
            "--quantity",
            "2",
            "--isin",
            "SE0000115446",
            "--currency",
            "SEK",
            "--market",
            "XSTO",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("greater than zero"));
}

#[test]
fn write_commands_match_the_compiled_feature() {
    let mut place = cli();
    place.args(["orders", "place", "--help"]);
    if cfg!(feature = "write") {
        place
            .assert()
            .success()
            .stdout(predicate::str::contains("--account"))
            .stdout(predicate::str::contains("--instrument"))
            .stdout(predicate::str::contains("--price"));
    } else {
        place
            .assert()
            .failure()
            .stderr(predicate::str::contains("unrecognized subcommand"));
    }
}

#[test]
fn removed_api_commands_do_not_parse() {
    cli()
        .args(["api", "call", "getStock"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unrecognized subcommand"));
}

#[test]
fn shell_completion_generation_uses_the_semantic_tree() {
    cli()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("_avanzarr"))
        .stdout(predicate::str::contains("positions"))
        .stdout(predicate::str::contains("api call").not());
}
