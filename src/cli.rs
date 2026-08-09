use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use qrcode::{QrCode, render::unicode};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::time::sleep;
use zeroize::Zeroizing;

#[cfg(feature = "write")]
use crate::domain::{FundAllocation, TriggerKind, ValueKind};
use crate::{
    Error, Result,
    auth::{AuthManager, AuthenticationApi, BankIdCollect, BankIdState},
    domain::{
        CreditKind, Date, InstrumentId, InstrumentType, OrderCondition, OrderSide, PositiveDecimal,
        Reference, Task, TimePeriod, TransactionQuery,
    },
    presentation::{present, sanitize_terminal},
    secrets::{Credentials, KeyringStore},
};

#[derive(Debug, Parser)]
#[command(
    name = "avanzarr",
    version,
    about = "Unofficial research CLI for Avanza",
    arg_required_else_help = true
)]
#[cfg_attr(
    feature = "write",
    command(
        long_about = "Inspect or manage an Avanza account through human-oriented brokerage commands. This unofficial research tool uses an undocumented interface that may change."
    )
)]
#[cfg_attr(
    not(feature = "write"),
    command(
        long_about = "Inspect an Avanza account through human-oriented brokerage commands. This unofficial research tool uses an undocumented interface that may change."
    )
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

    #[arg(long, global = true, help = "Print a versioned JSON envelope")]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Show the features compiled into this executable.
    Capabilities,
    /// Show the account overview.
    Overview,
    /// List trading accounts.
    Accounts(AccountsArgs),
    /// List holdings across one account or all accounts.
    Positions(PositionsArgs),
    /// List cash and security transactions.
    Transactions(TransactionsArgs),
    /// Inspect portfolio values and performance.
    Performance(PerformanceArgs),
    /// Inspect the portfolio insights report.
    Insights(InsightsArgs),
    /// Inspect credited or uncredited account information.
    Credit(CreditArgs),
    /// List current customer offers.
    Offers(OffersArgs),
    /// Download contract-note PDFs.
    ContractNotes(ContractNotesArgs),
    /// Search instruments and inspect cross-market information.
    Instruments(InstrumentsArgs),
    /// Inspect stocks and stock market data.
    Stocks(StocksArgs),
    /// Inspect certificates.
    Certificates(CertificatesArgs),
    /// Inspect warrants.
    Warrants(WarrantsArgs),
    /// Inspect ETFs.
    Etfs(EtfsArgs),
    #[cfg_attr(feature = "write", doc = "Inspect funds or place fund orders.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect funds.")]
    Funds(FundsArgs),
    #[cfg_attr(feature = "write", doc = "Inspect or manage exchange orders.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect exchange orders.")]
    Orders(OrdersArgs),
    /// List completed deals.
    Deals(DealsArgs),
    #[cfg_attr(feature = "write", doc = "Inspect or manage stop-loss orders.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect stop-loss orders.")]
    StopLoss(StopLossArgs),
    #[cfg_attr(feature = "write", doc = "Inspect or manage watchlists.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect watchlists.")]
    Watchlists(WatchlistsArgs),
    #[cfg_attr(feature = "write", doc = "Inspect or manage monthly savings.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect monthly savings.")]
    Savings(SavingsArgs),
    /// Browse Avanza inspiration lists.
    Ideas(IdeasArgs),
    #[cfg_attr(feature = "write", doc = "Inspect or manage price alerts.")]
    #[cfg_attr(not(feature = "write"), doc = "Inspect price alerts.")]
    Alerts(AlertsArgs),
    /// Follow live account or market events.
    Streams(StreamsArgs),
    /// Manage authentication and stored credentials.
    Auth(AuthArgs),
    /// Generate shell completion code.
    Completions { shell: Shell },
}

#[derive(Debug, Args)]
struct AccountsArgs {
    #[command(subcommand)]
    command: AccountsCommand,
}

#[derive(Debug, Subcommand)]
enum AccountsCommand {
    /// List accounts that can trade.
    List,
}

#[derive(Debug, Args)]
struct PositionsArgs {
    #[command(subcommand)]
    command: PositionsCommand,
}

#[derive(Debug, Subcommand)]
enum PositionsCommand {
    /// List positions. Use an exact account name or account-url:ID.
    List {
        #[arg(long)]
        account: Option<Reference>,
    },
}

#[derive(Debug, Args)]
struct TransactionsArgs {
    #[command(subcommand)]
    command: TransactionsCommand,
}

#[derive(Debug, Subcommand)]
enum TransactionsCommand {
    /// List transactions in a date range.
    List(TransactionListArgs),
}

#[derive(Debug, Args)]
struct TransactionListArgs {
    /// First date to include.
    #[arg(long)]
    from: Date,
    /// Last date to include.
    #[arg(long)]
    to: Date,
    /// Exact account name or account-url:ID. Repeat to select accounts.
    #[arg(long)]
    account: Vec<Reference>,
    /// Maximum number of transactions.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
    /// Include calculated result fields.
    #[arg(long)]
    include_result: bool,
    /// Avanza transaction category.
    #[arg(long)]
    transaction_type: Option<Reference>,
    /// Restrict results to an ISIN.
    #[arg(long)]
    isin: Option<Reference>,
}

#[derive(Debug, Args)]
struct PerformanceArgs {
    #[command(subcommand)]
    command: PerformanceCommand,
}

#[derive(Debug, Subcommand)]
enum PerformanceCommand {
    /// Show values on one or more dates.
    Values(PerformanceValuesArgs),
    /// Show the performance chart for a period.
    Chart(PerformanceChartArgs),
}

#[derive(Debug, Args)]
struct PerformanceValuesArgs {
    /// Opaque account-encrypted:ID. Repeat for more accounts.
    #[arg(long, required = true)]
    account: Vec<Reference>,
    /// Date to inspect. Repeat for more dates.
    #[arg(long, required = true)]
    date: Vec<Date>,
}

#[derive(Debug, Args)]
struct PerformanceChartArgs {
    /// Opaque account-scrambled:ID. Repeat for more accounts.
    #[arg(long, required = true)]
    account: Vec<Reference>,
    /// Chart period.
    #[arg(long)]
    period: TimePeriod,
}

#[derive(Debug, Args)]
struct InsightsArgs {
    #[command(subcommand)]
    command: InsightsCommand,
}

#[derive(Debug, Subcommand)]
enum InsightsCommand {
    /// Show insights for selected accounts.
    Show(InsightsShowArgs),
}

#[derive(Debug, Args)]
struct InsightsShowArgs {
    /// Exact account name or account:ID. Repeat for more accounts.
    #[arg(long, required = true)]
    account: Vec<Reference>,
    /// Report period.
    #[arg(long)]
    period: TimePeriod,
}

#[derive(Debug, Args)]
struct CreditArgs {
    #[command(subcommand)]
    command: CreditCommand,
}

#[derive(Debug, Subcommand)]
enum CreditCommand {
    /// Show credit information.
    Show { kind: CreditKind },
}

#[derive(Debug, Args)]
struct OffersArgs {
    #[command(subcommand)]
    command: OffersCommand,
}

#[derive(Debug, Subcommand)]
enum OffersCommand {
    /// List current offers.
    List,
}

#[derive(Debug, Args)]
struct ContractNotesArgs {
    #[command(subcommand)]
    command: ContractNotesCommand,
}

#[derive(Debug, Subcommand)]
enum ContractNotesCommand {
    /// Download one contract note.
    Download(ContractNoteDownloadArgs),
}

#[derive(Debug, Args)]
struct ContractNoteDownloadArgs {
    /// Contract-note identifier.
    note: Reference,
    /// Exact account name or account-url:ID.
    #[arg(long)]
    account: Reference,
    /// Destination PDF path.
    #[arg(long)]
    output: PathBuf,
    /// Replace an existing file.
    #[arg(long)]
    force: bool,
}

#[derive(Debug, Args)]
struct InstrumentsArgs {
    #[command(subcommand)]
    command: InstrumentsCommand,
}

#[derive(Debug, Subcommand)]
enum InstrumentsCommand {
    /// Search by name, ticker, or ISIN.
    Search(InstrumentSearchArgs),
    /// Show news for an orderbook.
    News(InstrumentRefArgs),
    /// Show forum posts for an orderbook.
    Forum(InstrumentRefArgs),
    /// Show a market-maker chart.
    MarketMakerChart(ChartArgs),
}

#[derive(Debug, Args)]
struct InstrumentSearchArgs {
    /// Name, ticker, or ISIN.
    query: Reference,
    /// Instrument type. Repeat to include more types.
    #[arg(long = "type")]
    types: Vec<InstrumentType>,
    /// Maximum search results.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=100))]
    limit: u32,
}

#[derive(Debug, Args)]
struct InstrumentRefArgs {
    /// Human reference or orderbook:ID.
    instrument: Reference,
}

#[derive(Debug, Args)]
struct ChartArgs {
    /// Human reference or orderbook:ID.
    instrument: Reference,
    /// Chart period.
    #[arg(long)]
    period: TimePeriod,
}

#[derive(Debug, Args)]
struct StocksArgs {
    #[command(subcommand)]
    command: StocksCommand,
}

#[derive(Debug, Subcommand)]
enum StocksCommand {
    /// Show a stock overview.
    Show(InstrumentRefArgs),
    /// Show detailed stock data.
    Details(InstrumentRefArgs),
    /// Show the latest quote.
    Quote(InstrumentRefArgs),
    /// Show current order depth.
    Depth(InstrumentRefArgs),
    /// Show marketplace information.
    Market(InstrumentRefArgs),
    /// Show the latest off-hours price.
    OffHours(InstrumentRefArgs),
    /// Show a price chart.
    Chart(ChartArgs),
    /// Compare two price charts.
    Compare(CompareArgs),
    /// Show stock analysis. Use instrument:ID for an opaque identifier.
    Analysis { instrument: InstrumentId },
    /// Show trading orderbook and market data.
    Trading(InstrumentRefArgs),
}

#[derive(Debug, Args)]
struct CompareArgs {
    /// First human reference or orderbook:ID.
    instrument: Reference,
    /// Second human reference or orderbook:ID.
    other: Reference,
    /// Chart period.
    #[arg(long)]
    period: TimePeriod,
}

#[derive(Debug, Args)]
struct CertificatesArgs {
    #[command(subcommand)]
    command: CertificatesCommand,
}

#[derive(Debug, Subcommand)]
enum CertificatesCommand {
    /// Show a certificate overview.
    Show(InstrumentRefArgs),
    /// Show certificate details.
    Details(InstrumentRefArgs),
}

#[derive(Debug, Args)]
struct WarrantsArgs {
    #[command(subcommand)]
    command: WarrantsCommand,
}

#[derive(Debug, Subcommand)]
enum WarrantsCommand {
    /// Show a warrant overview.
    Show(InstrumentRefArgs),
    /// Show warrant details.
    Details(InstrumentRefArgs),
}

#[derive(Debug, Args)]
struct EtfsArgs {
    #[command(subcommand)]
    command: EtfsCommand,
}

#[derive(Debug, Subcommand)]
enum EtfsCommand {
    /// Show ETF details. Use instrument:ID for an opaque identifier.
    Show { instrument: InstrumentId },
}

#[derive(Debug, Args)]
struct FundsArgs {
    #[command(subcommand)]
    command: FundsCommand,
}

#[derive(Debug, Subcommand)]
enum FundsCommand {
    /// Show fund information. Use instrument:ID for an opaque identifier.
    Show { fund: InstrumentId },
    #[cfg(feature = "write")]
    /// Buy a fund by amount.
    Buy(FundBuyArgs),
    #[cfg(feature = "write")]
    /// Sell fund units.
    Sell(FundSellArgs),
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct FundBuyArgs {
    /// Fund orderbook reference.
    fund: Reference,
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
    /// Amount to invest.
    #[arg(long)]
    amount: PositiveDecimal,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct FundSellArgs {
    /// Fund orderbook reference.
    fund: Reference,
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
    /// Number of units to sell.
    #[arg(long)]
    units: PositiveDecimal,
}

#[derive(Debug, Args)]
struct OrdersArgs {
    #[command(subcommand)]
    command: OrdersCommand,
}

#[derive(Debug, Subcommand)]
enum OrdersCommand {
    /// List active and recent orders.
    List,
    /// Show one order.
    Show {
        order: Reference,
        /// Exact account name or account:ID.
        #[arg(long)]
        account: Reference,
    },
    /// Validate an order and calculate its preliminary fee.
    Preview(OrderPreviewArgs),
    #[cfg(feature = "write")]
    /// Place an exchange order.
    Place(OrderPlaceArgs),
    #[cfg(feature = "write")]
    /// Change an exchange order.
    Update(OrderUpdateArgs),
    #[cfg(feature = "write")]
    /// Cancel an exchange order.
    Cancel(OrderCancelArgs),
}

#[derive(Debug, Args)]
struct OrderCommonArgs {
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
    /// Human stock reference or orderbook:ID.
    #[arg(long)]
    instrument: Reference,
    /// Buy or sell.
    #[arg(long)]
    side: OrderSide,
    /// Limit price.
    #[arg(long)]
    price: PositiveDecimal,
    /// Number of units.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    quantity: u64,
    /// Last valid date.
    #[arg(long)]
    valid_until: Option<Date>,
    /// Fill condition.
    #[arg(long, default_value = "normal")]
    condition: OrderCondition,
}

#[derive(Debug, Args)]
struct OrderPreviewArgs {
    #[command(flatten)]
    order: OrderCommonArgs,
    /// Instrument ISIN.
    #[arg(long)]
    isin: Reference,
    /// Trading currency, such as SEK.
    #[arg(long)]
    currency: Reference,
    /// Marketplace code used by Avanza.
    #[arg(long)]
    market: Reference,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct OrderPlaceArgs {
    #[command(flatten)]
    order: OrderCommonArgs,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct OrderUpdateArgs {
    /// Order identifier.
    order: Reference,
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
    /// New limit price.
    #[arg(long)]
    price: PositiveDecimal,
    /// New number of units.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    quantity: u64,
    /// New last valid date.
    #[arg(long)]
    valid_until: Option<Date>,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct OrderCancelArgs {
    /// Order identifier.
    order: Reference,
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
}

#[derive(Debug, Args)]
struct DealsArgs {
    #[command(subcommand)]
    command: DealsCommand,
}

#[derive(Debug, Subcommand)]
enum DealsCommand {
    /// List completed deals.
    List,
}

#[derive(Debug, Args)]
struct StopLossArgs {
    #[command(subcommand)]
    command: StopLossCommand,
}

#[derive(Debug, Subcommand)]
enum StopLossCommand {
    /// List stop-loss orders.
    List,
    /// Show one stop-loss order.
    Show(StopLossRefArgs),
    #[cfg(feature = "write")]
    /// Create a stop-loss order.
    Create(StopLossCreateArgs),
    #[cfg(feature = "write")]
    /// Change a stop-loss order.
    Update(StopLossUpdateArgs),
    #[cfg(feature = "write")]
    /// Cancel a stop-loss order.
    Cancel(StopLossRefArgs),
}

#[derive(Debug, Args)]
struct StopLossRefArgs {
    /// Stop-loss order identifier.
    rule: Reference,
    /// Exact account name or account-url:ID.
    #[arg(long)]
    account: Reference,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct StopLossCommonArgs {
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
    /// Human stock reference or orderbook:ID.
    #[arg(long)]
    instrument: Reference,
    /// Optional parent stop-loss identifier.
    #[arg(long)]
    parent: Option<Reference>,
    /// Trigger comparison.
    #[arg(long)]
    trigger: TriggerKind,
    /// Trigger value.
    #[arg(long)]
    trigger_value: PositiveDecimal,
    /// Whether the trigger is a price or percentage.
    #[arg(long)]
    trigger_value_kind: ValueKind,
    /// Last date when the trigger is active.
    #[arg(long)]
    trigger_until: Date,
    /// Allow a market-maker quote to trigger the rule.
    #[arg(long)]
    market_maker_quote: bool,
    /// Buy or sell when triggered.
    #[arg(long)]
    side: OrderSide,
    /// Order price or percentage offset.
    #[arg(long)]
    price: PositiveDecimal,
    /// Number of units.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    quantity: u64,
    /// Number of days the created order remains valid.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    valid_days: u64,
    /// Whether the order value is a price or percentage.
    #[arg(long)]
    price_kind: ValueKind,
    /// Permit short selling.
    #[arg(long)]
    short_selling: bool,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct StopLossCreateArgs {
    #[command(flatten)]
    common: StopLossCommonArgs,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct StopLossUpdateArgs {
    /// Stop-loss order identifier.
    rule: Reference,
    #[command(flatten)]
    common: StopLossCommonArgs,
    /// Trigger all child rules when this rule fires.
    #[arg(long)]
    trigger_all_children: bool,
}

#[derive(Debug, Args)]
struct WatchlistsArgs {
    #[command(subcommand)]
    command: WatchlistsCommand,
}

#[derive(Debug, Subcommand)]
enum WatchlistsCommand {
    /// List watchlists and their contents.
    List,
    #[cfg(feature = "write")]
    /// Add an instrument to a watchlist.
    Add(WatchlistChangeArgs),
    #[cfg(feature = "write")]
    /// Remove an instrument from a watchlist.
    Remove(WatchlistChangeArgs),
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct WatchlistChangeArgs {
    /// Watchlist identifier.
    watchlist: Reference,
    /// Instrument identifier. The instrument:ID prefix is optional.
    instrument: InstrumentId,
}

#[derive(Debug, Args)]
struct SavingsArgs {
    #[command(subcommand)]
    command: SavingsCommand,
}

#[derive(Debug, Subcommand)]
enum SavingsCommand {
    /// List all plans or plans for one account.
    List {
        /// Exact account name or account:ID.
        #[arg(long)]
        account: Option<Reference>,
    },
    #[cfg(feature = "write")]
    /// Create a monthly fund-saving plan.
    Create(SavingsCreateArgs),
    #[cfg(feature = "write")]
    /// Pause a monthly saving.
    Pause(SavingRefArgs),
    #[cfg(feature = "write")]
    /// Resume a monthly saving.
    Resume(SavingRefArgs),
    #[cfg(feature = "write")]
    /// Delete a monthly saving.
    Delete(SavingRefArgs),
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct SavingRefArgs {
    /// Saving identifier.
    saving: Reference,
    /// Exact account name or account:ID.
    #[arg(long)]
    account: Reference,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct SavingsCreateArgs {
    /// Exact account name or account:ID.
    account: Reference,
    /// Monthly amount in whole currency units.
    #[arg(long, value_parser = clap::value_parser!(u64).range(100..))]
    amount: u64,
    /// Day when Avanza debits the external account.
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=31))]
    debit_day: u8,
    /// Day when Avanza buys the funds.
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=31))]
    fund_day: u8,
    /// Fund distribution in FUND=PERCENT form. Repeat; the total must be 100.
    #[arg(long = "fund", required = true)]
    funds: Vec<FundAllocation>,
}

#[derive(Debug, Args)]
struct IdeasArgs {
    #[command(subcommand)]
    command: IdeasCommand,
}

#[derive(Debug, Subcommand)]
enum IdeasCommand {
    /// List inspiration collections.
    List,
    /// Show one inspiration collection.
    Show { list: Reference },
}

#[derive(Debug, Args)]
struct AlertsArgs {
    #[command(subcommand)]
    command: AlertsCommand,
}

#[derive(Debug, Subcommand)]
enum AlertsCommand {
    /// List alerts for an instrument.
    List(InstrumentRefArgs),
    #[cfg(feature = "write")]
    /// Create a price alert.
    Create(AlertCreateArgs),
    #[cfg(feature = "write")]
    /// Delete a price alert.
    Delete(AlertDeleteArgs),
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct AlertCreateArgs {
    /// Human stock reference or orderbook:ID.
    instrument: Reference,
    /// Alert price.
    #[arg(long)]
    price: PositiveDecimal,
    /// Last valid date.
    #[arg(long)]
    until: Date,
    /// Send a push notification.
    #[arg(long)]
    push: bool,
    /// Send an email.
    #[arg(long)]
    email: bool,
    /// Send an SMS.
    #[arg(long)]
    sms: bool,
}

#[cfg(feature = "write")]
#[derive(Debug, Args)]
struct AlertDeleteArgs {
    /// Alert identifier.
    alert: Reference,
    /// Human stock reference or orderbook:ID.
    #[arg(long)]
    instrument: Reference,
}

#[derive(Debug, Args)]
struct StreamsArgs {
    #[command(subcommand)]
    command: StreamsCommand,
}

#[derive(Debug, Subcommand)]
enum StreamsCommand {
    /// Follow order-depth events for an instrument.
    Depth(StreamDepthArgs),
    /// Follow exchange-order events.
    Orders(StreamResumeArgs),
    /// Follow stop-loss events.
    StopLoss(StreamResumeArgs),
}

#[derive(Debug, Args)]
struct StreamDepthArgs {
    /// Human stock reference or orderbook:ID.
    instrument: Reference,
    /// Resume after this event identifier.
    #[arg(long)]
    after: Option<Reference>,
}

#[derive(Debug, Args)]
struct StreamResumeArgs {
    /// Resume after this event identifier.
    #[arg(long)]
    after: Option<Reference>,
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

pub async fn run(cli: Cli) -> Result<()> {
    let Cli {
        profile,
        json,
        command,
    } = cli;
    match command {
        Command::Capabilities => present("capabilities", false, &capabilities(), json),
        Command::Auth(auth) => run_auth(&profile, auth, json).await,
        Command::Completions { shell } => {
            let mut command = Cli::command();
            let name = command.get_name().to_owned();
            generate(shell, &mut command, name, &mut io::stdout());
            Ok(())
        }
        command => run_brokerage(&profile, command, json).await,
    }
}

fn capabilities() -> Value {
    let read_commands = [
        "accounts",
        "alerts",
        "certificates",
        "contract-notes",
        "credit",
        "deals",
        "etfs",
        "funds",
        "ideas",
        "insights",
        "instruments",
        "offers",
        "orders",
        "overview",
        "performance",
        "positions",
        "savings",
        "stocks",
        "stop-loss",
        "streams",
        "transactions",
        "warrants",
        "watchlists",
    ];
    json!({
        "build_mode": if cfg!(feature = "write") { "read-write" } else { "read-only" },
        "writes_compiled": cfg!(feature = "write"),
        "write_command_count": if cfg!(feature = "write") { 16 } else { 0 },
        "authentication": ["bankid", "totp"],
        "command_groups": read_commands,
    })
}

async fn run_brokerage(profile: &str, command: Command, json_output: bool) -> Result<()> {
    let task = task_from_command(command);
    crate::brokerage::run_task(profile, task, json_output).await
}

#[allow(clippy::too_many_lines)]
fn task_from_command(command: Command) -> Task {
    match command {
        Command::Overview => Task::Overview,
        Command::Accounts(args) => match args.command {
            AccountsCommand::List => Task::AccountsList,
        },
        Command::Positions(args) => match args.command {
            PositionsCommand::List { account } => Task::PositionsList { account },
        },
        Command::Transactions(args) => match args.command {
            TransactionsCommand::List(args) => Task::TransactionsList(TransactionQuery {
                from: args.from,
                to: args.to,
                accounts: args.account,
                limit: args.limit,
                include_result: args.include_result,
                transaction_type: args.transaction_type,
                isin: args.isin,
            }),
        },
        Command::Performance(args) => match args.command {
            PerformanceCommand::Values(args) => Task::PerformanceValues {
                accounts: args.account,
                dates: args.date,
            },
            PerformanceCommand::Chart(args) => Task::PerformanceChart {
                accounts: args.account,
                period: args.period,
            },
        },
        Command::Insights(args) => match args.command {
            InsightsCommand::Show(args) => Task::InsightsShow {
                accounts: args.account,
                period: args.period,
            },
        },
        Command::Credit(args) => match args.command {
            CreditCommand::Show { kind } => Task::CreditShow { kind },
        },
        Command::Offers(args) => match args.command {
            OffersCommand::List => Task::OffersList,
        },
        Command::ContractNotes(args) => match args.command {
            ContractNotesCommand::Download(args) => Task::ContractNoteDownload {
                note: args.note,
                account: args.account,
                output: args.output,
                force: args.force,
            },
        },
        Command::Instruments(args) => match args.command {
            InstrumentsCommand::Search(args) => Task::InstrumentsSearch {
                query: args.query,
                types: args.types,
                limit: args.limit,
            },
            InstrumentsCommand::News(args) => Task::InstrumentsNews {
                instrument: args.instrument,
            },
            InstrumentsCommand::Forum(args) => Task::InstrumentsForum {
                instrument: args.instrument,
            },
            InstrumentsCommand::MarketMakerChart(args) => Task::MarketMakerChart {
                instrument: args.instrument,
                period: args.period,
            },
        },
        Command::Stocks(args) => match args.command {
            StocksCommand::Show(args) => Task::StockShow {
                instrument: args.instrument,
            },
            StocksCommand::Details(args) => Task::StockDetails {
                instrument: args.instrument,
            },
            StocksCommand::Quote(args) => Task::StockQuote {
                instrument: args.instrument,
            },
            StocksCommand::Depth(args) => Task::StockDepth {
                instrument: args.instrument,
            },
            StocksCommand::Market(args) => Task::StockMarket {
                instrument: args.instrument,
            },
            StocksCommand::OffHours(args) => Task::StockOffHours {
                instrument: args.instrument,
            },
            StocksCommand::Chart(args) => Task::StockChart {
                instrument: args.instrument,
                period: args.period,
            },
            StocksCommand::Compare(args) => Task::StockCompare {
                instrument: args.instrument,
                other: args.other,
                period: args.period,
            },
            StocksCommand::Analysis { instrument } => Task::StockAnalysis { instrument },
            StocksCommand::Trading(args) => Task::StockTrading {
                instrument: args.instrument,
            },
        },
        Command::Certificates(args) => match args.command {
            CertificatesCommand::Show(args) => Task::CertificateShow {
                instrument: args.instrument,
            },
            CertificatesCommand::Details(args) => Task::CertificateDetails {
                instrument: args.instrument,
            },
        },
        Command::Warrants(args) => match args.command {
            WarrantsCommand::Show(args) => Task::WarrantShow {
                instrument: args.instrument,
            },
            WarrantsCommand::Details(args) => Task::WarrantDetails {
                instrument: args.instrument,
            },
        },
        Command::Etfs(args) => match args.command {
            EtfsCommand::Show { instrument } => Task::EtfShow { instrument },
        },
        Command::Funds(args) => match args.command {
            FundsCommand::Show { fund } => Task::FundShow { fund },
            #[cfg(feature = "write")]
            FundsCommand::Buy(args) => Task::FundBuy {
                fund: args.fund,
                account: args.account,
                amount: args.amount,
            },
            #[cfg(feature = "write")]
            FundsCommand::Sell(args) => Task::FundSell {
                fund: args.fund,
                account: args.account,
                units: args.units,
            },
        },
        Command::Orders(args) => match args.command {
            OrdersCommand::List => Task::OrdersList,
            OrdersCommand::Show { order, account } => Task::OrderShow { order, account },
            OrdersCommand::Preview(args) => Task::OrderPreview {
                order: order_spec(args.order),
                isin: args.isin,
                currency: args.currency,
                market: args.market,
            },
            #[cfg(feature = "write")]
            OrdersCommand::Place(args) => Task::OrderPlace {
                order: order_spec(args.order),
            },
            #[cfg(feature = "write")]
            OrdersCommand::Update(args) => Task::OrderUpdate {
                order: args.order,
                account: args.account,
                price: args.price,
                quantity: args.quantity,
                valid_until: args.valid_until,
            },
            #[cfg(feature = "write")]
            OrdersCommand::Cancel(args) => Task::OrderCancel {
                order: args.order,
                account: args.account,
            },
        },
        Command::Deals(args) => match args.command {
            DealsCommand::List => Task::DealsList,
        },
        Command::StopLoss(args) => match args.command {
            StopLossCommand::List => Task::StopLossList,
            StopLossCommand::Show(args) => Task::StopLossShow {
                rule: args.rule,
                account: args.account,
            },
            #[cfg(feature = "write")]
            StopLossCommand::Create(args) => Task::StopLossCreate {
                spec: stop_loss_spec(args.common),
            },
            #[cfg(feature = "write")]
            StopLossCommand::Update(args) => Task::StopLossUpdate {
                rule: args.rule,
                spec: stop_loss_spec(args.common),
                trigger_all_children: args.trigger_all_children,
            },
            #[cfg(feature = "write")]
            StopLossCommand::Cancel(args) => Task::StopLossCancel {
                rule: args.rule,
                account: args.account,
            },
        },
        Command::Watchlists(args) => match args.command {
            WatchlistsCommand::List => Task::WatchlistsList,
            #[cfg(feature = "write")]
            WatchlistsCommand::Add(args) => Task::WatchlistAdd {
                watchlist: args.watchlist,
                instrument: args.instrument,
            },
            #[cfg(feature = "write")]
            WatchlistsCommand::Remove(args) => Task::WatchlistRemove {
                watchlist: args.watchlist,
                instrument: args.instrument,
            },
        },
        Command::Savings(args) => match args.command {
            SavingsCommand::List { account } => Task::SavingsList { account },
            #[cfg(feature = "write")]
            SavingsCommand::Create(args) => Task::SavingsCreate {
                account: args.account,
                amount: args.amount,
                debit_day: args.debit_day,
                fund_day: args.fund_day,
                funds: args.funds,
            },
            #[cfg(feature = "write")]
            SavingsCommand::Pause(args) => Task::SavingsPause {
                saving: args.saving,
                account: args.account,
            },
            #[cfg(feature = "write")]
            SavingsCommand::Resume(args) => Task::SavingsResume {
                saving: args.saving,
                account: args.account,
            },
            #[cfg(feature = "write")]
            SavingsCommand::Delete(args) => Task::SavingsDelete {
                saving: args.saving,
                account: args.account,
            },
        },
        Command::Ideas(args) => match args.command {
            IdeasCommand::List => Task::IdeasList,
            IdeasCommand::Show { list } => Task::IdeaShow { list },
        },
        Command::Alerts(args) => match args.command {
            AlertsCommand::List(args) => Task::AlertsList {
                instrument: args.instrument,
            },
            #[cfg(feature = "write")]
            AlertsCommand::Create(args) => Task::AlertCreate {
                instrument: args.instrument,
                price: args.price,
                until: args.until,
                push: args.push,
                email: args.email,
                sms: args.sms,
            },
            #[cfg(feature = "write")]
            AlertsCommand::Delete(args) => Task::AlertDelete {
                alert: args.alert,
                instrument: args.instrument,
            },
        },
        Command::Streams(args) => match args.command {
            StreamsCommand::Depth(args) => Task::StreamDepth {
                instrument: args.instrument,
                after: args.after,
            },
            StreamsCommand::Orders(args) => Task::StreamOrders { after: args.after },
            StreamsCommand::StopLoss(args) => Task::StreamStopLoss { after: args.after },
        },
        Command::Capabilities | Command::Auth(_) | Command::Completions { .. } => {
            unreachable!("non-brokerage commands were handled before task conversion")
        }
    }
}

#[cfg(test)]
pub(crate) fn task_from_args_for_test<const N: usize>(arguments: [&str; N]) -> Task {
    let cli = Cli::try_parse_from(arguments).expect("fixture command must parse");
    match cli.command {
        Command::Capabilities | Command::Auth(_) | Command::Completions { .. } => {
            panic!("fixture command must be a brokerage task")
        }
        command => task_from_command(command),
    }
}

fn order_spec(args: OrderCommonArgs) -> crate::domain::OrderSpec {
    crate::domain::OrderSpec {
        account: args.account,
        instrument: args.instrument,
        side: args.side,
        price: args.price,
        quantity: args.quantity,
        valid_until: args.valid_until,
        condition: args.condition,
    }
}

#[cfg(feature = "write")]
fn stop_loss_spec(args: StopLossCommonArgs) -> crate::domain::StopLossSpec {
    crate::domain::StopLossSpec {
        account: args.account,
        instrument: args.instrument,
        parent: args.parent,
        trigger: args.trigger,
        trigger_value: args.trigger_value,
        trigger_value_kind: args.trigger_value_kind,
        trigger_until: args.trigger_until,
        market_maker_quote: args.market_maker_quote,
        side: args.side,
        price: args.price,
        quantity: args.quantity,
        valid_days: args.valid_days,
        price_kind: args.price_kind,
        short_selling: args.short_selling,
    }
}

async fn run_auth(profile: &str, args: AuthArgs, json_output: bool) -> Result<()> {
    let manager = manager(profile)?;
    match args.command {
        AuthCommand::Totp(totp) => match totp.command {
            TotpCommand::Configure => configure_totp(&manager, json_output),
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
                present(
                    "authentication",
                    false,
                    &json!({
                        "logged_in": status.logged_in,
                        "greeting_name": status.greeting_name,
                        "profile": profile,
                    }),
                    json_output,
                )
            }
        },
        AuthCommand::Bankid => bankid_login(profile, &manager, json_output).await,
        AuthCommand::Status => {
            let credentials = manager.credentials_configured()?;
            let session = manager.valid_session().await?;
            let session_configured = manager.session_configured()?;
            present(
                "authentication-status",
                false,
                &json!({
                    "profile": profile,
                    "credentials_configured": credentials,
                    "session_configured": session_configured,
                    "session_valid": session.is_some(),
                }),
                json_output,
            )
        }
        AuthCommand::Remove => {
            manager.remove()?;
            present(
                "authentication",
                false,
                &json!({"profile": profile, "removed": true}),
                json_output,
            )
        }
    }
}

fn configure_totp(manager: &AuthManager, json_output: bool) -> Result<()> {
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
    present(
        "authentication",
        false,
        &json!({"configured": true}),
        json_output,
    )
}

async fn bankid_login(profile: &str, manager: &AuthManager, json_output: bool) -> Result<()> {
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
                    eprintln!("{}", bankid_hint_line(hint));
                }
            }
            BankIdState::Complete => {
                let index = select_login(&collected)?;
                let status = session.bankid_select_login(&collected, index).await?;
                manager.replace_with_bankid_session(&session)?;
                return present(
                    "authentication",
                    false,
                    &json!({
                        "logged_in": status.logged_in,
                        "greeting_name": status.greeting_name,
                        "profile": profile,
                    }),
                    json_output,
                );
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
    eprintln!("{}\n{image}", bankid_expiry_line(&start.expires));
    Ok(())
}

fn bankid_hint_line(hint: &str) -> String {
    format!("BankID: {}", sanitize_terminal(hint))
}

fn bankid_expiry_line(expires: &str) -> String {
    format!(
        "Scan this code with BankID. It expires {}.",
        sanitize_terminal(expires)
    )
}

fn bankid_login_line(index: usize, username: &str, accounts: &[&str]) -> String {
    let accounts = accounts
        .iter()
        .map(|account| sanitize_terminal(account))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "  {}. {} ({accounts})",
        index + 1,
        sanitize_terminal(username)
    )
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
            .collect::<Vec<_>>();
        eprintln!(
            "{}",
            bankid_login_line(index, login.username.expose_secret(), &accounts)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn command_tree_contains_human_tasks_and_no_api_group() {
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("positions"));
        assert!(help.contains("orders"));
        assert!(help.contains("watchlists"));
        assert!(!help.contains("api call"));
        assert!(!help.contains("OpenAPI operation"));
        if cfg!(feature = "write") {
            assert!(help.starts_with("Inspect or manage an Avanza account"));
            assert!(help.contains("Inspect or manage exchange orders"));
            assert!(help.contains("Inspect funds or place fund orders"));
        } else {
            assert!(help.starts_with("Inspect an Avanza account"));
            assert!(!help.starts_with("Inspect or manage an Avanza account"));
            assert!(help.contains("Inspect exchange orders"));
            assert!(help.contains("Inspect funds"));
            assert!(!help.contains("Inspect or manage exchange orders"));
            assert!(!help.contains("Inspect funds or place fund orders"));
        }
    }

    #[test]
    fn default_command_tree_has_no_write_commands() {
        if !cfg!(feature = "write") {
            assert!(Cli::try_parse_from(["avanzarr", "orders", "place"]).is_err());
            assert!(Cli::try_parse_from(["avanzarr", "alerts", "create"]).is_err());
            assert!(Cli::try_parse_from(["avanzarr", "savings", "delete"]).is_err());
        }
    }

    #[cfg(feature = "write")]
    #[test]
    fn watchlist_commands_accept_only_instrument_identifiers() {
        assert!(
            Cli::try_parse_from([
                "avanzarr",
                "watchlists",
                "add",
                "watchlist-1",
                "instrument:41567",
            ])
            .is_ok()
        );
        assert!(
            Cli::try_parse_from(["avanzarr", "watchlists", "remove", "watchlist-1", "41567",])
                .is_ok()
        );
        assert!(
            Cli::try_parse_from([
                "avanzarr",
                "watchlists",
                "add",
                "watchlist-1",
                "orderbook:5247",
            ])
            .is_err()
        );
    }

    #[test]
    fn semantic_manifest_and_brokerage_help_are_bidirectional() {
        let command = Cli::command();
        let mut paths = BTreeSet::new();
        collect_brokerage_paths(&command, "", &mut paths);
        let manifest = crate::domain::semantic_operations()
            .map(|entry| entry.command.to_owned())
            .collect::<BTreeSet<_>>();
        assert_eq!(paths, manifest);
    }

    #[test]
    fn bankid_terminal_lines_escape_dynamic_control_characters() {
        let hint = bankid_hint_line("wait\u{1b}[2J\u{7}");
        let expiry = bankid_expiry_line("soon\rnow");
        let login = bankid_login_line(0, "user\u{1b}[31m", &["ISK\u{7}", "KF\nnext"]);

        for line in [&hint, &expiry, &login] {
            assert!(!line.chars().any(char::is_control));
        }
        assert!(hint.contains(r"\u{1b}"));
        assert!(hint.contains(r"\u{7}"));
        assert!(expiry.contains(r"\u{d}"));
        assert!(login.contains(r"\u{a}"));
    }

    fn collect_brokerage_paths(
        command: &clap::Command,
        prefix: &str,
        paths: &mut BTreeSet<String>,
    ) {
        for child in command.get_subcommands() {
            let name = child.get_name();
            let path = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix} {name}")
            };
            if matches!(
                path.as_str(),
                "auth" | "capabilities" | "completions" | "help"
            ) || path.starts_with("auth ")
            {
                continue;
            }
            if child.has_subcommands() {
                collect_brokerage_paths(child, &path, paths);
            } else {
                paths.insert(path);
            }
        }
    }

    #[cfg(feature = "write")]
    #[test]
    #[allow(clippy::too_many_lines)]
    fn every_mutation_has_a_typed_human_command() {
        let commands = [
            vec![
                "avanzarr",
                "orders",
                "place",
                "--account",
                "a",
                "--instrument",
                "i",
                "--side",
                "buy",
                "--price",
                "1",
                "--quantity",
                "1",
            ],
            vec![
                "avanzarr",
                "orders",
                "update",
                "o",
                "--account",
                "a",
                "--price",
                "1",
                "--quantity",
                "1",
            ],
            vec!["avanzarr", "orders", "cancel", "o", "--account", "a"],
            vec![
                "avanzarr",
                "stop-loss",
                "create",
                "--account",
                "a",
                "--instrument",
                "i",
                "--trigger",
                "less-or-equal",
                "--trigger-value",
                "1",
                "--trigger-value-kind",
                "monetary",
                "--trigger-until",
                "2026-08-10",
                "--side",
                "sell",
                "--price",
                "1",
                "--quantity",
                "1",
                "--valid-days",
                "1",
                "--price-kind",
                "monetary",
            ],
            vec![
                "avanzarr",
                "stop-loss",
                "update",
                "s",
                "--account",
                "a",
                "--instrument",
                "i",
                "--trigger",
                "less-or-equal",
                "--trigger-value",
                "1",
                "--trigger-value-kind",
                "monetary",
                "--trigger-until",
                "2026-08-10",
                "--side",
                "sell",
                "--price",
                "1",
                "--quantity",
                "1",
                "--valid-days",
                "1",
                "--price-kind",
                "monetary",
            ],
            vec!["avanzarr", "stop-loss", "cancel", "s", "--account", "a"],
            vec!["avanzarr", "watchlists", "add", "w", "i"],
            vec!["avanzarr", "watchlists", "remove", "w", "i"],
            vec![
                "avanzarr",
                "funds",
                "buy",
                "f",
                "--account",
                "a",
                "--amount",
                "100",
            ],
            vec![
                "avanzarr",
                "funds",
                "sell",
                "f",
                "--account",
                "a",
                "--units",
                "1",
            ],
            vec![
                "avanzarr",
                "savings",
                "create",
                "a",
                "--amount",
                "100",
                "--debit-day",
                "1",
                "--fund-day",
                "2",
                "--fund",
                "f=100",
            ],
            vec!["avanzarr", "savings", "pause", "s", "--account", "a"],
            vec!["avanzarr", "savings", "resume", "s", "--account", "a"],
            vec!["avanzarr", "savings", "delete", "s", "--account", "a"],
            vec![
                "avanzarr",
                "alerts",
                "create",
                "i",
                "--price",
                "1",
                "--until",
                "2026-08-10",
                "--push",
            ],
            vec!["avanzarr", "alerts", "delete", "p", "--instrument", "i"],
        ];
        for command in commands {
            assert!(Cli::try_parse_from(command).is_ok());
        }
    }
}
