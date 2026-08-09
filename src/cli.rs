use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use qrcode::{QrCode, render::unicode};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt},
    time::sleep,
};
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    auth::{AuthManager, AuthenticationApi, BankIdCollect, BankIdState},
    operation::{Access, Operation, ParameterLocation, callable_operations, find_operation},
    secrets::{Credentials, KeyringStore},
    service::{ResponseKind, response_kind, write_response},
    transport::{HttpSession, MAX_REQUEST_BODY_BYTES, OperationInput},
};

#[derive(Debug, Parser)]
#[command(
    name = "avanzarr",
    version,
    about = "Unofficial research CLI for Avanza's undocumented web API",
    arg_required_else_help = true
)]
pub struct Cli {
    #[arg(
        long,
        global = true,
        env = "AVANZARR_PROFILE",
        default_value = "default",
        help = "Credential-store profile"
    )]
    profile: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show the operations compiled into this executable.
    Capabilities,
    /// Manage authentication and stored credentials.
    Auth(AuthArgs),
    /// Inspect or call a fixed API operation.
    Api(ApiArgs),
    /// Generate shell completion code.
    Completions { shell: Shell },
}

#[derive(Debug, Args)]
struct AuthArgs {
    #[command(subcommand)]
    command: AuthCommand,
}

#[derive(Debug, Subcommand)]
enum AuthCommand {
    /// Provision or use username, password, and TOTP authentication.
    Totp(TotpArgs),
    /// Complete an interactive `BankID` login.
    Bankid,
    /// Check local configuration and validate a stored session.
    Status,
    /// Remove credentials and session data from the credential store.
    Remove,
}

#[derive(Debug, Args)]
struct TotpArgs {
    #[command(subcommand)]
    command: TotpCommand,
}

#[derive(Debug, Subcommand)]
enum TotpCommand {
    /// Prompt for credentials and save them in the OS credential store.
    Configure,
    /// Reuse a valid session or log in with stored TOTP credentials.
    Login,
}

#[derive(Debug, Args)]
struct ApiArgs {
    #[command(subcommand)]
    command: ApiCommand,
}

#[derive(Debug, Subcommand)]
enum ApiCommand {
    /// List the callable operations in this executable as JSON.
    List,
    /// Describe one callable operation as JSON.
    Describe { operation: String },
    /// Call one fixed operation.
    Call(CallArgs),
}

#[derive(Debug, Args)]
struct CallArgs {
    /// `OpenAPI` operation ID.
    operation: String,

    /// Operation parameter in NAME=VALUE form. Repeat for array parameters.
    #[arg(long = "param", value_name = "NAME=VALUE")]
    parameters: Vec<String>,

    /// JSON request body file, or - for standard input.
    #[arg(long, value_name = "FILE")]
    body: Option<PathBuf>,

    /// Write the response to this file instead of standard output.
    #[arg(long, value_name = "FILE")]
    output: Option<PathBuf>,

    /// Replace an existing output file.
    #[arg(long, requires = "output")]
    force: bool,
}

pub async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Capabilities => print_json(&capabilities()),
        Command::Api(api) => run_api(&cli.profile, api).await,
        Command::Auth(auth) => run_auth(&cli.profile, auth).await,
        Command::Completions { shell } => {
            let mut command = Cli::command();
            let name = command.get_name().to_owned();
            generate(shell, &mut command, name, &mut io::stdout());
            Ok(())
        }
    }
}

fn capabilities() -> Value {
    let operations = callable_operations().collect::<Vec<_>>();
    json!({
        "buildMode": if cfg!(feature = "write") { "read-write" } else { "read-only" },
        "operationCount": operations.len(),
        "mutationCount": operations.iter().filter(|operation| operation.is_mutation()).count(),
        "authentication": ["bankid", "totp"],
        "fixedOrigin": crate::transport::AVANZA_ORIGIN,
    })
}

async fn run_api(profile: &str, args: ApiArgs) -> Result<()> {
    match args.command {
        ApiCommand::List => {
            let values = callable_operations()
                .map(operation_json)
                .collect::<Vec<_>>();
            print_json(&Value::Array(values))
        }
        ApiCommand::Describe { operation } => {
            let operation = find_operation(&operation)
                .ok_or_else(|| Error::OperationUnavailable(operation.clone()))?;
            print_json(&operation_json(operation))
        }
        ApiCommand::Call(args) => run_call(profile, args).await,
    }
}

async fn run_call(profile: &str, args: CallArgs) -> Result<()> {
    let operation = find_operation(&args.operation)
        .ok_or_else(|| Error::OperationUnavailable(args.operation.clone()))?;
    let body = match args.body.as_deref() {
        Some(path) => Some(read_json(path).await?),
        None => None,
    };
    let input = OperationInput {
        parameters: parse_parameters(&args.parameters)?,
        body,
    };
    let public_session = HttpSession::empty()?;
    public_session.validate_input(operation, &input)?;
    let output = args
        .output
        .as_deref()
        .map(|path| prepare_output(path, args.force))
        .transpose()?;
    let manager = match operation.access() {
        Access::Public => None,
        Access::Authenticated => Some(manager(profile)?),
        Access::Authentication => {
            return Err(Error::OperationUnavailable(operation.id().into()));
        }
    };
    let session = match &manager {
        Some(manager) => manager.totp_session().await?,
        None => public_session,
    };
    let response = session.execute(operation, &input).await?;
    let kind = response_kind(&response);
    write_call_response(response, kind, output).await?;
    if let Some(manager) = manager {
        manager.persist_session(&session)?;
    }
    Ok(())
}

async fn write_call_response(
    response: reqwest::Response,
    kind: ResponseKind,
    output: Option<PreparedOutput>,
) -> Result<()> {
    if !response.status().is_success() {
        return Err(Error::Api(response.status().as_u16()));
    }
    if let Some(mut output) = output {
        let writer = output.temporary.reopen().map_err(Error::Io)?;
        let mut file = File::from_std(writer);
        write_response(response, &mut file).await?;
        tokio::io::AsyncWriteExt::flush(&mut file)
            .await
            .map_err(Error::Io)?;
        drop(file);
        output
            .temporary
            .as_file_mut()
            .sync_all()
            .map_err(Error::Io)?;
        persist_output(output.temporary, &output.destination, output.force)?;
        return Ok(());
    }
    let mut stdout = tokio::io::stdout();
    if kind == ResponseKind::EventStream {
        write_response(response, &mut stdout).await?;
        return Ok(());
    }
    let mut buffered = Vec::new();
    let final_kind = write_response(response, &mut buffered).await?;
    if final_kind == ResponseKind::Binary && io::stdout().is_terminal() {
        return Err(Error::InvalidInput(
            "binary responses require --output when standard output is a terminal".into(),
        ));
    }
    tokio::io::AsyncWriteExt::write_all(&mut stdout, &buffered)
        .await
        .map_err(Error::Io)?;
    tokio::io::AsyncWriteExt::flush(&mut stdout)
        .await
        .map_err(Error::Io)?;
    Ok(())
}

async fn run_auth(profile: &str, args: AuthArgs) -> Result<()> {
    let manager = manager(profile)?;
    match args.command {
        AuthCommand::Totp(totp) => match totp.command {
            TotpCommand::Configure => configure_totp(&manager),
            TotpCommand::Login => {
                let mut session = manager.totp_session().await?;
                let status = match session.session_status().await {
                    Ok(status) => status,
                    Err(Error::Api(401 | 403) | Error::SessionInvalid) => {
                        manager.remove_session()?;
                        return Err(Error::Authentication);
                    }
                    Err(error) => return Err(error),
                };
                manager.persist_verified_session(&session, &status)?;
                print_json(&json!({
                    "loggedIn": status.logged_in,
                    "greetingName": status.greeting_name,
                    "profile": profile,
                }))
            }
        },
        AuthCommand::Bankid => bankid_login(profile, &manager).await,
        AuthCommand::Status => {
            let credentials = manager.credentials_configured()?;
            let session = manager.valid_session().await?;
            let session_configured = manager.session_configured()?;
            print_json(&json!({
                "profile": profile,
                "credentialsConfigured": credentials,
                "sessionConfigured": session_configured,
                "sessionValid": session.is_some(),
            }))
        }
        AuthCommand::Remove => {
            manager.remove()?;
            print_json(&json!({"profile": profile, "removed": true}))
        }
    }
}

fn configure_totp(manager: &AuthManager) -> Result<()> {
    if !io::stdin().is_terminal() {
        return Err(Error::InvalidInput(
            "TOTP credential provisioning requires an interactive terminal".into(),
        ));
    }
    let username =
        Zeroizing::new(rpassword::prompt_password("Avanza username: ").map_err(Error::Io)?);
    let password =
        Zeroizing::new(rpassword::prompt_password("Avanza password: ").map_err(Error::Io)?);
    let seed = Zeroizing::new(rpassword::prompt_password("Base32 TOTP seed: ").map_err(Error::Io)?);
    let credentials = Credentials::new(&username, &password, &seed)?;
    manager.store_credentials(&credentials)?;
    print_json(&json!({"configured": true}))
}

async fn bankid_login(profile: &str, manager: &AuthManager) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(Error::InvalidInput(
            "BankID login requires an interactive terminal".into(),
        ));
    }
    let mut session = manager.bankid_session()?;
    let mut start = session.bankid_start().await?;
    show_bankid_qr(&start)?;
    let mut restart_used = false;
    for _ in 0..150 {
        sleep(Duration::from_secs(2)).await;
        let collected = session.bankid_collect().await?;
        match collected.state {
            BankIdState::Outstanding => {
                if let Some(hint) = collected.hint.as_deref().or(collected.hint_code.as_deref()) {
                    eprintln!("BankID: {hint}");
                }
            }
            BankIdState::Complete => {
                let index = select_login(&collected)?;
                let status = session.bankid_select_login(&collected, index).await?;
                manager.replace_with_bankid_session(&session)?;
                return print_json(&json!({
                    "loggedIn": status.logged_in,
                    "greetingName": status.greeting_name,
                    "profile": profile,
                }));
            }
            BankIdState::Failed if !restart_used => {
                restart_used = true;
                start = session.bankid_restart().await?;
                show_bankid_qr(&start)?;
            }
            BankIdState::Failed => return Err(Error::Authentication),
            BankIdState::Unknown(_) => {
                return Err(Error::InvalidResponse("unknown BankID state".into()));
            }
        }
    }
    Err(Error::Authentication)
}

fn show_bankid_qr(start: &crate::auth::BankIdStart) -> Result<()> {
    let code = QrCode::new(start.qr_token.expose_secret().as_bytes())
        .map_err(|_| Error::InvalidResponse("BankID QR token is invalid".into()))?;
    let image = code.render::<unicode::Dense1x2>().quiet_zone(true).build();
    eprintln!(
        "Scan this code with BankID. It expires {}.\n{image}",
        start.expires
    );
    Ok(())
}

fn select_login(collected: &BankIdCollect) -> Result<usize> {
    if collected.logins.is_empty() {
        return Err(Error::BankIdSelectionRequired);
    }
    if collected.logins.len() == 1 {
        return Ok(0);
    }
    eprintln!("Choose a BankID login:");
    for (index, login) in collected.logins.iter().enumerate() {
        let accounts = login
            .accounts
            .iter()
            .map(|account| account.account_name.as_str())
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        eprintln!(
            "  {}. {} ({accounts})",
            index + 1,
            login.username.expose_secret()
        );
    }
    eprint!("Selection: ");
    io::stderr().flush().map_err(Error::Io)?;
    let mut value = String::new();
    io::stdin().read_line(&mut value).map_err(Error::Io)?;
    let selected = value
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|selected| (1..=collected.logins.len()).contains(selected))
        .ok_or_else(|| Error::InvalidInput("invalid BankID login selection".into()))?;
    Ok(selected - 1)
}

fn manager(profile: &str) -> Result<AuthManager> {
    AuthManager::new(profile.to_owned(), Arc::new(KeyringStore))
}

fn temporary_output(path: &Path) -> Result<tempfile::NamedTempFile> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    tempfile::Builder::new()
        .prefix(".avanzarr-")
        .tempfile_in(parent)
        .map_err(Error::Io)
}

struct PreparedOutput {
    temporary: tempfile::NamedTempFile,
    destination: PathBuf,
    force: bool,
}

fn prepare_output(path: &Path, force: bool) -> Result<PreparedOutput> {
    if path.try_exists().map_err(Error::Io)? {
        if !path.is_file() {
            return Err(Error::InvalidInput(
                "output path exists and is not a regular file".into(),
            ));
        }
        if !force {
            return Err(Error::InvalidInput(
                "output file already exists; use --force to replace it".into(),
            ));
        }
    }
    Ok(PreparedOutput {
        temporary: temporary_output(path)?,
        destination: path.to_owned(),
        force,
    })
}

fn persist_output(file: tempfile::NamedTempFile, path: &Path, force: bool) -> Result<()> {
    let result = if force {
        file.persist(path).map(|_| ())
    } else {
        file.persist_noclobber(path).map(|_| ())
    };
    result.map_err(|error| Error::Io(error.error))
}

fn operation_json(operation: &Operation) -> Value {
    let parameters = operation
        .parameters()
        .iter()
        .map(|parameter| {
            json!({
                "name": parameter.name(),
                "in": match parameter.location() {
                    ParameterLocation::Path => "path",
                    ParameterLocation::Query => "query",
                    ParameterLocation::Header => "header",
                },
                "required": parameter.is_required(),
                "repeated": parameter.is_repeated(),
                "constant": parameter.constant(),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "id": operation.id(),
        "method": operation.method().as_str(),
        "path": operation.path(),
        "summary": operation.summary(),
        "tag": operation.tag(),
        "access": match operation.access() {
            Access::Public => "public",
            Access::Authenticated => "authenticated",
            Access::Authentication => "authentication",
        },
        "mutation": operation.is_mutation(),
        "bodyAllowed": operation.allows_body(),
        "bodyRequired": operation.requires_body(),
        "streaming": operation.is_streaming(),
        "evidence": operation.evidence(),
        "availability": operation.availability(),
        "parameters": parameters,
    })
}

fn parse_parameters(values: &[String]) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
    let mut parsed = std::collections::BTreeMap::<String, Vec<String>>::new();
    for value in values {
        let (name, value) = value
            .split_once('=')
            .ok_or_else(|| Error::InvalidInput("parameters must use NAME=VALUE syntax".into()))?;
        if name.is_empty() {
            return Err(Error::InvalidInput(
                "parameter names cannot be empty".into(),
            ));
        }
        parsed
            .entry(name.to_owned())
            .or_default()
            .push(value.to_owned());
    }
    Ok(parsed)
}

async fn read_json(path: &Path) -> Result<Value> {
    let bytes = if path == Path::new("-") {
        read_limited(tokio::io::stdin(), MAX_REQUEST_BODY_BYTES).await?
    } else {
        let file = File::open(path).await.map_err(Error::Io)?;
        read_limited(file, MAX_REQUEST_BODY_BYTES).await?
    };
    serde_json::from_slice(&bytes)
        .map_err(|_| Error::InvalidInput("request body is not valid JSON".into()))
}

async fn read_limited<R>(reader: R, limit: usize) -> Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    let mut reader = reader.take((limit + 1) as u64);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.map_err(Error::Io)?;
    if bytes.len() > limit {
        return Err(Error::InvalidInput(format!(
            "request body exceeds {limit} bytes"
        )));
    }
    Ok(bytes)
}

fn print_json(value: &Value) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    serde_json::to_writer_pretty(&mut writer, value)
        .map_err(|error| Error::Io(io::Error::other(error)))?;
    writer.write_all(b"\n").map_err(Error::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn repeated_parameters_preserve_every_value() {
        let parsed = parse_parameters(&[
            "ids=1".to_owned(),
            "ids=2".to_owned(),
            "period=one_month".to_owned(),
        ])
        .unwrap();
        assert_eq!(parsed["ids"], ["1", "2"]);
        assert_eq!(parsed["period"], ["one_month"]);
        assert!(parse_parameters(&["missing-separator".to_owned()]).is_err());
    }

    #[tokio::test]
    async fn standard_input_reader_enforces_its_limit() {
        let (mut writer, reader) = tokio::io::duplex(32);
        let task = tokio::spawn(async move {
            writer.write_all(b"12345").await.unwrap();
        });
        assert!(read_limited(reader, 4).await.is_err());
        task.await.unwrap();
    }

    #[test]
    fn output_is_published_only_after_an_atomic_commit() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("response.json");
        std::fs::write(&destination, b"old").unwrap();
        assert!(prepare_output(&destination, false).is_err());

        let mut partial = prepare_output(&destination, true).unwrap();
        partial.temporary.write_all(b"partial").unwrap();
        drop(partial);
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");

        let mut no_clobber = temporary_output(&destination).unwrap();
        no_clobber.write_all(b"new").unwrap();
        assert!(persist_output(no_clobber, &destination, false).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");

        let mut replacement = prepare_output(&destination, true).unwrap();
        replacement.temporary.write_all(b"new").unwrap();
        persist_output(
            replacement.temporary,
            &replacement.destination,
            replacement.force,
        )
        .unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
    }

    #[test]
    fn output_is_prepared_before_a_request_can_be_sent() {
        let directory = tempfile::tempdir().unwrap();
        let missing_parent = directory.path().join("missing/response.json");
        assert!(prepare_output(&missing_parent, false).is_err());

        let existing_directory = directory.path().join("destination");
        std::fs::create_dir(&existing_directory).unwrap();
        assert!(prepare_output(&existing_directory, true).is_err());

        let destination = directory.path().join("new-response.json");
        let prepared = prepare_output(&destination, false).unwrap();
        assert!(!destination.exists());
        drop(prepared);
        assert!(!destination.exists());
    }
}
