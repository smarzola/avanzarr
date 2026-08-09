use std::{collections::BTreeMap, fmt, path::PathBuf, str::FromStr};

use clap::ValueEnum;
use serde_json::{Map, Number, Value, json};

use crate::{Error, Result, operation::find_operation, transport::OperationInput};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticOperation {
    pub operation_id: &'static str,
    pub command: &'static str,
    pub kind: &'static str,
    pub mutation: bool,
}

macro_rules! read_operations {
    ($(($id:literal, $command:literal, $kind:literal)),+ $(,)?) => {
        &[
            $(SemanticOperation {
                operation_id: $id,
                command: $command,
                kind: $kind,
                mutation: false,
            }),+
        ]
    };
}

const READ_SEMANTIC_OPERATIONS: &[SemanticOperation] = read_operations![
    (
        "searchInstruments",
        "instruments search",
        "instrument-search"
    ),
    ("getStock", "stocks show", "stock"),
    ("getCertificate", "certificates show", "certificate"),
    ("getWarrant", "warrants show", "warrant"),
    ("getStockDetails", "stocks details", "stock-details"),
    (
        "getCertificateDetails",
        "certificates details",
        "certificate-details"
    ),
    ("getWarrantDetails", "warrants details", "warrant-details"),
    ("getStockQuote", "stocks quote", "stock-quote"),
    ("getStockOrderDepth", "stocks depth", "stock-depth"),
    ("getStockMarketplace", "stocks market", "stock-market"),
    ("getOffHoursPrice", "stocks off-hours", "off-hours-price"),
    ("getStockPriceChart", "stocks chart", "stock-chart"),
    (
        "compareStockPriceCharts",
        "stocks compare",
        "stock-comparison"
    ),
    (
        "getMarketMakerPriceChart",
        "instruments market-maker-chart",
        "market-maker-chart"
    ),
    ("getInstrumentNews", "instruments news", "instrument-news"),
    (
        "getInstrumentForum",
        "instruments forum",
        "instrument-forum"
    ),
    ("getAccountOverview", "overview", "overview"),
    ("getTradingAccounts", "accounts list", "accounts"),
    ("getAccountPositions", "positions list", "positions"),
    ("getAllAccountPositions", "positions list", "positions"),
    ("getTransactions", "transactions list", "transactions"),
    (
        "getAggregatedAccountValues",
        "performance values",
        "account-values"
    ),
    ("getOrders", "orders list", "orders"),
    ("getOrder", "orders show", "order"),
    (
        "getTradingOrderbook",
        "stocks trading",
        "trading-instrument"
    ),
    (
        "getTradingMarketData",
        "stocks trading",
        "trading-instrument"
    ),
    ("validateOrder", "orders preview", "order-preview"),
    ("getPreliminaryFee", "orders preview", "order-preview"),
    ("getStopLossOrders", "stop-loss list", "stop-loss-orders"),
    ("getStopLossOrder", "stop-loss show", "stop-loss-order"),
    ("streamOrderDepth", "streams depth", "order-depth-event"),
    ("streamOrders", "streams orders", "order-event"),
    (
        "streamStopLossOrders",
        "streams stop-loss",
        "stop-loss-event"
    ),
    (
        "getAccountPerformanceChart",
        "performance chart",
        "performance-chart"
    ),
    ("getCreditInfo", "credit show", "credit"),
    ("getWatchlists", "watchlists list", "watchlists"),
    ("getFundInfo", "funds show", "fund"),
    ("getStockAnalysis", "stocks analysis", "stock-analysis"),
    ("getEtfDetails", "etfs show", "etf"),
    ("getInsightsReport", "insights show", "insights"),
    ("getInspirationLists", "ideas list", "idea-lists"),
    ("getInspirationList", "ideas show", "idea-list"),
    ("getDeals", "deals list", "deals"),
    ("getMonthlySavings", "savings list", "monthly-savings"),
    (
        "getAccountMonthlySavings",
        "savings list",
        "monthly-savings"
    ),
    (
        "downloadContractNote",
        "contract-notes download",
        "contract-note"
    ),
    ("getPriceAlerts", "alerts list", "price-alerts"),
    ("getCustomerOffers", "offers list", "offers"),
];

#[cfg(feature = "write")]
const WRITE_SEMANTIC_OPERATIONS: &[SemanticOperation] = &[
    SemanticOperation {
        operation_id: "placeOrder",
        command: "orders place",
        kind: "order-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "modifyOrder",
        command: "orders update",
        kind: "order-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "deleteOrder",
        command: "orders cancel",
        kind: "order-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "deleteStopLossOrder",
        command: "stop-loss cancel",
        kind: "stop-loss-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "placeStopLossOrder",
        command: "stop-loss create",
        kind: "stop-loss-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "modifyStopLossOrder",
        command: "stop-loss update",
        kind: "stop-loss-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "addToWatchlist",
        command: "watchlists add",
        kind: "watchlist-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "removeFromWatchlist",
        command: "watchlists remove",
        kind: "watchlist-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "buyFund",
        command: "funds buy",
        kind: "fund-order-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "sellFund",
        command: "funds sell",
        kind: "fund-order-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "createMonthlySaving",
        command: "savings create",
        kind: "monthly-saving-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "pauseMonthlySaving",
        command: "savings pause",
        kind: "monthly-saving-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "resumeMonthlySaving",
        command: "savings resume",
        kind: "monthly-saving-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "deleteMonthlySaving",
        command: "savings delete",
        kind: "monthly-saving-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "createPriceAlert",
        command: "alerts create",
        kind: "price-alert-result",
        mutation: true,
    },
    SemanticOperation {
        operation_id: "deletePriceAlert",
        command: "alerts delete",
        kind: "price-alert-result",
        mutation: true,
    },
];

pub fn semantic_operations() -> impl Iterator<Item = &'static SemanticOperation> {
    READ_SEMANTIC_OPERATIONS
        .iter()
        .chain(write_semantic_operations())
}

#[cfg(feature = "write")]
fn write_semantic_operations() -> &'static [SemanticOperation] {
    WRITE_SEMANTIC_OPERATIONS
}

#[cfg(not(feature = "write"))]
fn write_semantic_operations() -> &'static [SemanticOperation] {
    &[]
}

#[must_use]
pub fn semantic_operation(operation_id: &str) -> Option<&'static SemanticOperation> {
    semantic_operations().find(|entry| entry.operation_id == operation_id)
}

#[derive(Clone, Debug)]
pub struct PlannedCall {
    pub operation: &'static crate::operation::Operation,
    pub input: OperationInput,
    pub kind: &'static str,
}

pub fn plan_call(operation_id: &'static str, input: OperationInput) -> Result<PlannedCall> {
    let semantic = semantic_operation(operation_id)
        .ok_or_else(|| Error::OperationUnavailable(operation_id.to_owned()))?;
    let operation = find_operation(operation_id)
        .ok_or_else(|| Error::OperationUnavailable(operation_id.to_owned()))?;
    if operation.is_mutation() != semantic.mutation {
        return Err(Error::InvalidResponse(
            "semantic operation classification is inconsistent".into(),
        ));
    }
    Ok(PlannedCall {
        operation,
        input,
        kind: semantic.kind,
    })
}

#[must_use]
pub fn no_input() -> OperationInput {
    OperationInput::default()
}

#[must_use]
pub fn parameters(values: impl IntoIterator<Item = (&'static str, String)>) -> OperationInput {
    let mut parameters = BTreeMap::<String, Vec<String>>::new();
    for (name, value) in values {
        parameters.entry(name.to_owned()).or_default().push(value);
    }
    OperationInput {
        parameters,
        body: None,
    }
}

#[must_use]
pub fn repeated_parameters(
    values: impl IntoIterator<Item = (&'static str, Vec<String>)>,
) -> OperationInput {
    OperationInput {
        parameters: values
            .into_iter()
            .map(|(name, values)| (name.to_owned(), values))
            .collect(),
        body: None,
    }
}

#[must_use]
pub fn body(value: Value) -> OperationInput {
    OperationInput {
        parameters: BTreeMap::new(),
        body: Some(value),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Date(String);

impl Date {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Date {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for Date {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let parts = value
            .split('-')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| "use a date in YYYY-MM-DD form".to_owned())?;
        if parts.len() != 3 || value.len() != 10 {
            return Err("use a date in YYYY-MM-DD form".into());
        }
        let (year, month, day) = (parts[0], parts[1], parts[2]);
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err("date month must be between 01 and 12".into()),
        };
        if day == 0 || day > days {
            return Err("date day is outside the selected month".into());
        }
        Ok(Self(value.to_owned()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PositiveDecimal(String);

impl PositiveDecimal {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn as_json_number(&self) -> Result<Value> {
        let number = Number::from_str(&self.0)
            .map_err(|_| Error::InvalidInput("decimal value is too large".into()))?;
        Ok(Value::Number(number))
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Reference(String);

impl Reference {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for Reference {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        if value.trim().is_empty() {
            return Err("value cannot be empty".into());
        }
        if value.chars().any(char::is_control) {
            return Err("value cannot contain control characters".into());
        }
        Ok(Self(value.to_owned()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstrumentId(String);

impl InstrumentId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl FromStr for InstrumentId {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Err("instrument identifier cannot be empty".into());
        }
        if value.chars().any(char::is_control) {
            return Err("instrument identifier cannot contain control characters".into());
        }
        if let Some((prefix, identifier)) = value.split_once(':') {
            if !prefix.eq_ignore_ascii_case("instrument") {
                return Err("use a bare instrument ID or instrument:ID".into());
            }
            let identifier = identifier.trim();
            if identifier.is_empty() {
                return Err("instrument:ID requires a nonempty ID".into());
            }
            if identifier.contains(':') {
                return Err("instrument:ID contains an unexpected colon".into());
            }
            return Ok(Self(identifier.to_owned()));
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for PositiveDecimal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for PositiveDecimal {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let (whole, fraction) = value
            .split_once('.')
            .map_or((value, None), |(a, b)| (a, Some(b)));
        if whole.is_empty()
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || fraction.is_some_and(|part| {
                part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit())
            })
        {
            return Err("use a positive decimal without a sign or exponent".into());
        }
        let positive = whole.bytes().any(|byte| byte != b'0')
            || fraction.is_some_and(|part| part.bytes().any(|byte| byte != b'0'));
        if !positive {
            return Err("value must be greater than zero".into());
        }
        Ok(Self(value.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum TimePeriod {
    Today,
    OneWeek,
    OneMonth,
    ThreeMonths,
    SixMonths,
    ThisYear,
    OneYear,
    Infinity,
}

impl TimePeriod {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::OneWeek => "one_week",
            Self::OneMonth => "one_month",
            Self::ThreeMonths => "three_months",
            Self::SixMonths => "six_months",
            Self::ThisYear => "this_year",
            Self::OneYear => "one_year",
            Self::Infinity => "infinity",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum InstrumentType {
    Stock,
    Fund,
    Bond,
    Option,
    FutureForward,
    Certificate,
    Warrant,
    ExchangeTradedFund,
    Index,
    PremiumBond,
    SubscriptionOption,
    EquityLinkedBond,
    Convertible,
}

impl InstrumentType {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Stock => "STOCK",
            Self::Fund => "FUND",
            Self::Bond => "BOND",
            Self::Option => "OPTION",
            Self::FutureForward => "FUTURE_FORWARD",
            Self::Certificate => "CERTIFICATE",
            Self::Warrant => "WARRANT",
            Self::ExchangeTradedFund => "EXCHANGE_TRADED_FUND",
            Self::Index => "INDEX",
            Self::PremiumBond => "PREMIUM_BOND",
            Self::SubscriptionOption => "SUBSCRIPTION_OPTION",
            Self::EquityLinkedBond => "EQUITY_LINKED_BOND",
            Self::Convertible => "CONVERTIBLE",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum OrderSide {
    Buy,
    Sell,
}

impl OrderSide {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Buy => "BUY",
            Self::Sell => "SELL",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum OrderCondition {
    Normal,
    FillOrKill,
}

impl OrderCondition {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::FillOrKill => "FILL_OR_KILL",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum CreditKind {
    Credited,
    Uncredited,
}

impl CreditKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Credited => "credited",
            Self::Uncredited => "uncredited",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum TriggerKind {
    LessOrEqual,
    MoreOrEqual,
}

impl TriggerKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::LessOrEqual => "LESS_OR_EQUAL",
            Self::MoreOrEqual => "MORE_OR_EQUAL",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ValueKind {
    Monetary,
    Percentage,
}

impl ValueKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Monetary => "MONETARY",
            Self::Percentage => "PERCENTAGE",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FundAllocation {
    pub fund: Reference,
    pub percent: u8,
}

impl FromStr for FundAllocation {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let (fund, percent) = value
            .split_once('=')
            .ok_or_else(|| "use FUND=PERCENT form".to_owned())?;
        let fund = fund.parse::<Reference>()?;
        let percent = percent
            .parse::<u8>()
            .map_err(|_| "fund percentage must be an integer from 0 to 100".to_owned())?;
        if percent > 100 {
            return Err("fund percentage must be an integer from 0 to 100".into());
        }
        Ok(Self { fund, percent })
    }
}

#[must_use]
pub fn search_body(query: &str, types: &[InstrumentType], limit: u32) -> Value {
    json!({
        "query": query,
        "searchFilter": {"types": types.iter().map(|kind| kind.wire()).collect::<Vec<_>>()},
        "screenSize": "DESKTOP",
        "originPath": "/hem/hem.html",
        "originPlatform": "PWA",
        "pagination": {"from": 0, "size": limit},
    })
}

pub struct OrderRequest<'a> {
    pub request_id: &'a str,
    pub account: &'a str,
    pub instrument: &'a str,
    pub side: OrderSide,
    pub price: &'a PositiveDecimal,
    pub volume: u64,
    pub valid_until: Option<&'a Date>,
    pub condition: OrderCondition,
}

#[derive(Debug)]
pub struct OrderSpec {
    pub account: Reference,
    pub instrument: Reference,
    pub side: OrderSide,
    pub price: PositiveDecimal,
    pub quantity: u64,
    pub valid_until: Option<Date>,
    pub condition: OrderCondition,
}

#[derive(Debug)]
pub struct TransactionQuery {
    pub from: Date,
    pub to: Date,
    pub accounts: Vec<Reference>,
    pub limit: Option<u32>,
    pub include_result: bool,
    pub transaction_type: Option<Reference>,
    pub isin: Option<Reference>,
}

#[cfg(feature = "write")]
#[derive(Debug)]
pub struct StopLossSpec {
    pub account: Reference,
    pub instrument: Reference,
    pub parent: Option<Reference>,
    pub trigger: TriggerKind,
    pub trigger_value: PositiveDecimal,
    pub trigger_value_kind: ValueKind,
    pub trigger_until: Date,
    pub market_maker_quote: bool,
    pub side: OrderSide,
    pub price: PositiveDecimal,
    pub quantity: u64,
    pub valid_days: u64,
    pub price_kind: ValueKind,
    pub short_selling: bool,
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Task {
    Overview,
    AccountsList,
    PositionsList {
        account: Option<Reference>,
    },
    TransactionsList(TransactionQuery),
    PerformanceValues {
        accounts: Vec<Reference>,
        dates: Vec<Date>,
    },
    PerformanceChart {
        accounts: Vec<Reference>,
        period: TimePeriod,
    },
    InsightsShow {
        accounts: Vec<Reference>,
        period: TimePeriod,
    },
    CreditShow {
        kind: CreditKind,
    },
    OffersList,
    ContractNoteDownload {
        note: Reference,
        account: Reference,
        output: PathBuf,
        force: bool,
    },
    InstrumentsSearch {
        query: Reference,
        types: Vec<InstrumentType>,
        limit: u32,
    },
    InstrumentsNews {
        instrument: Reference,
    },
    InstrumentsForum {
        instrument: Reference,
    },
    MarketMakerChart {
        instrument: Reference,
        period: TimePeriod,
    },
    StockShow {
        instrument: Reference,
    },
    StockDetails {
        instrument: Reference,
    },
    StockQuote {
        instrument: Reference,
    },
    StockDepth {
        instrument: Reference,
    },
    StockMarket {
        instrument: Reference,
    },
    StockOffHours {
        instrument: Reference,
    },
    StockChart {
        instrument: Reference,
        period: TimePeriod,
    },
    StockCompare {
        instrument: Reference,
        other: Reference,
        period: TimePeriod,
    },
    StockAnalysis {
        instrument: InstrumentId,
    },
    StockTrading {
        instrument: Reference,
    },
    CertificateShow {
        instrument: Reference,
    },
    CertificateDetails {
        instrument: Reference,
    },
    WarrantShow {
        instrument: Reference,
    },
    WarrantDetails {
        instrument: Reference,
    },
    EtfShow {
        instrument: InstrumentId,
    },
    FundShow {
        fund: InstrumentId,
    },
    #[cfg(feature = "write")]
    FundBuy {
        fund: Reference,
        account: Reference,
        amount: PositiveDecimal,
    },
    #[cfg(feature = "write")]
    FundSell {
        fund: Reference,
        account: Reference,
        units: PositiveDecimal,
    },
    OrdersList,
    OrderShow {
        order: Reference,
        account: Reference,
    },
    OrderPreview {
        order: OrderSpec,
        isin: Reference,
        currency: Reference,
        market: Reference,
    },
    #[cfg(feature = "write")]
    OrderPlace {
        order: OrderSpec,
    },
    #[cfg(feature = "write")]
    OrderUpdate {
        order: Reference,
        account: Reference,
        price: PositiveDecimal,
        quantity: u64,
        valid_until: Option<Date>,
    },
    #[cfg(feature = "write")]
    OrderCancel {
        order: Reference,
        account: Reference,
    },
    DealsList,
    StopLossList,
    StopLossShow {
        rule: Reference,
        account: Reference,
    },
    #[cfg(feature = "write")]
    StopLossCreate {
        spec: StopLossSpec,
    },
    #[cfg(feature = "write")]
    StopLossUpdate {
        rule: Reference,
        spec: StopLossSpec,
        trigger_all_children: bool,
    },
    #[cfg(feature = "write")]
    StopLossCancel {
        rule: Reference,
        account: Reference,
    },
    WatchlistsList,
    #[cfg(feature = "write")]
    WatchlistAdd {
        watchlist: Reference,
        instrument: InstrumentId,
    },
    #[cfg(feature = "write")]
    WatchlistRemove {
        watchlist: Reference,
        instrument: InstrumentId,
    },
    SavingsList {
        account: Option<Reference>,
    },
    #[cfg(feature = "write")]
    SavingsCreate {
        account: Reference,
        amount: u64,
        debit_day: u8,
        fund_day: u8,
        funds: Vec<FundAllocation>,
    },
    #[cfg(feature = "write")]
    SavingsPause {
        saving: Reference,
        account: Reference,
    },
    #[cfg(feature = "write")]
    SavingsResume {
        saving: Reference,
        account: Reference,
    },
    #[cfg(feature = "write")]
    SavingsDelete {
        saving: Reference,
        account: Reference,
    },
    IdeasList,
    IdeaShow {
        list: Reference,
    },
    AlertsList {
        instrument: Reference,
    },
    #[cfg(feature = "write")]
    AlertCreate {
        instrument: Reference,
        price: PositiveDecimal,
        until: Date,
        push: bool,
        email: bool,
        sms: bool,
    },
    #[cfg(feature = "write")]
    AlertDelete {
        alert: Reference,
        instrument: Reference,
    },
    StreamDepth {
        instrument: Reference,
        after: Option<Reference>,
    },
    StreamOrders {
        after: Option<Reference>,
    },
    StreamStopLoss {
        after: Option<Reference>,
    },
}

impl Task {
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub const fn command_path(&self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::AccountsList => "accounts list",
            Self::PositionsList { .. } => "positions list",
            Self::TransactionsList(_) => "transactions list",
            Self::PerformanceValues { .. } => "performance values",
            Self::PerformanceChart { .. } => "performance chart",
            Self::InsightsShow { .. } => "insights show",
            Self::CreditShow { .. } => "credit show",
            Self::OffersList => "offers list",
            Self::ContractNoteDownload { .. } => "contract-notes download",
            Self::InstrumentsSearch { .. } => "instruments search",
            Self::InstrumentsNews { .. } => "instruments news",
            Self::InstrumentsForum { .. } => "instruments forum",
            Self::MarketMakerChart { .. } => "instruments market-maker-chart",
            Self::StockShow { .. } => "stocks show",
            Self::StockDetails { .. } => "stocks details",
            Self::StockQuote { .. } => "stocks quote",
            Self::StockDepth { .. } => "stocks depth",
            Self::StockMarket { .. } => "stocks market",
            Self::StockOffHours { .. } => "stocks off-hours",
            Self::StockChart { .. } => "stocks chart",
            Self::StockCompare { .. } => "stocks compare",
            Self::StockAnalysis { .. } => "stocks analysis",
            Self::StockTrading { .. } => "stocks trading",
            Self::CertificateShow { .. } => "certificates show",
            Self::CertificateDetails { .. } => "certificates details",
            Self::WarrantShow { .. } => "warrants show",
            Self::WarrantDetails { .. } => "warrants details",
            Self::EtfShow { .. } => "etfs show",
            Self::FundShow { .. } => "funds show",
            #[cfg(feature = "write")]
            Self::FundBuy { .. } => "funds buy",
            #[cfg(feature = "write")]
            Self::FundSell { .. } => "funds sell",
            Self::OrdersList => "orders list",
            Self::OrderShow { .. } => "orders show",
            Self::OrderPreview { .. } => "orders preview",
            #[cfg(feature = "write")]
            Self::OrderPlace { .. } => "orders place",
            #[cfg(feature = "write")]
            Self::OrderUpdate { .. } => "orders update",
            #[cfg(feature = "write")]
            Self::OrderCancel { .. } => "orders cancel",
            Self::DealsList => "deals list",
            Self::StopLossList => "stop-loss list",
            Self::StopLossShow { .. } => "stop-loss show",
            #[cfg(feature = "write")]
            Self::StopLossCreate { .. } => "stop-loss create",
            #[cfg(feature = "write")]
            Self::StopLossUpdate { .. } => "stop-loss update",
            #[cfg(feature = "write")]
            Self::StopLossCancel { .. } => "stop-loss cancel",
            Self::WatchlistsList => "watchlists list",
            #[cfg(feature = "write")]
            Self::WatchlistAdd { .. } => "watchlists add",
            #[cfg(feature = "write")]
            Self::WatchlistRemove { .. } => "watchlists remove",
            Self::SavingsList { .. } => "savings list",
            #[cfg(feature = "write")]
            Self::SavingsCreate { .. } => "savings create",
            #[cfg(feature = "write")]
            Self::SavingsPause { .. } => "savings pause",
            #[cfg(feature = "write")]
            Self::SavingsResume { .. } => "savings resume",
            #[cfg(feature = "write")]
            Self::SavingsDelete { .. } => "savings delete",
            Self::IdeasList => "ideas list",
            Self::IdeaShow { .. } => "ideas show",
            Self::AlertsList { .. } => "alerts list",
            #[cfg(feature = "write")]
            Self::AlertCreate { .. } => "alerts create",
            #[cfg(feature = "write")]
            Self::AlertDelete { .. } => "alerts delete",
            Self::StreamDepth { .. } => "streams depth",
            Self::StreamOrders { .. } => "streams orders",
            Self::StreamStopLoss { .. } => "streams stop-loss",
        }
    }
}

pub fn order_body(request: &OrderRequest<'_>) -> Result<Value> {
    let mut object = Map::new();
    object.insert("isDividendReinvestment".into(), Value::Bool(false));
    object.insert("requestId".into(), Value::String(request.request_id.into()));
    object.insert("price".into(), request.price.as_json_number()?);
    object.insert("volume".into(), Value::Number(request.volume.into()));
    object.insert("accountId".into(), Value::String(request.account.into()));
    object.insert("side".into(), Value::String(request.side.wire().into()));
    object.insert(
        "orderbookId".into(),
        Value::String(request.instrument.into()),
    );
    object.insert(
        "validUntil".into(),
        request
            .valid_until
            .map_or(Value::Null, |date| Value::String(date.to_string())),
    );
    object.insert(
        "condition".into(),
        Value::String(request.condition.wire().into()),
    );
    Ok(Value::Object(object))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation::callable_operations;
    use std::collections::BTreeSet;

    #[test]
    fn semantic_manifest_matches_the_compiled_callable_registry() {
        let registry = callable_operations()
            .map(crate::operation::Operation::id)
            .collect::<BTreeSet<_>>();
        let manifest = semantic_operations()
            .map(|operation| operation.operation_id)
            .collect::<BTreeSet<_>>();
        assert_eq!(manifest, registry);
        assert_eq!(
            manifest.len(),
            if cfg!(feature = "write") { 64 } else { 48 }
        );
    }

    #[test]
    fn semantic_manifest_is_unique_and_classifies_both_directions() {
        let entries = semantic_operations().collect::<Vec<_>>();
        let unique = entries
            .iter()
            .map(|entry| entry.operation_id)
            .collect::<BTreeSet<_>>();
        assert_eq!(entries.len(), unique.len());
        for entry in entries {
            let operation = find_operation(entry.operation_id).unwrap();
            assert_eq!(entry.mutation, operation.is_mutation());
            assert!(!entry.command.is_empty());
            assert!(!entry.kind.is_empty());
        }
    }

    #[test]
    fn domain_values_reject_malformed_inputs() {
        assert!("2024-02-29".parse::<Date>().is_ok());
        assert!("2023-02-29".parse::<Date>().is_err());
        assert!("1.25".parse::<PositiveDecimal>().is_ok());
        assert!("0".parse::<PositiveDecimal>().is_err());
        assert!("-1".parse::<PositiveDecimal>().is_err());
        assert!("fund-a=100".parse::<FundAllocation>().is_ok());
        assert!("fund-a=101".parse::<FundAllocation>().is_err());
        assert!("fund\u{1b}=100".parse::<FundAllocation>().is_err());
        assert!("account".parse::<Reference>().is_ok());
        assert!("".parse::<Reference>().is_err());
        assert!("bad\u{1b}".parse::<Reference>().is_err());
        assert_eq!("41567".parse::<InstrumentId>().unwrap().as_str(), "41567");
        assert_eq!(
            "instrument:41567".parse::<InstrumentId>().unwrap().as_str(),
            "41567"
        );
        assert!("orderbook:5247".parse::<InstrumentId>().is_err());
        assert!("instrument:".parse::<InstrumentId>().is_err());
        assert!("instrument:a:b".parse::<InstrumentId>().is_err());
        assert!("bad\u{1b}".parse::<InstrumentId>().is_err());
    }

    #[test]
    fn order_request_uses_typed_values() {
        let price = "12.50".parse().unwrap();
        let date = "2026-08-10".parse().unwrap();
        let value = order_body(&OrderRequest {
            request_id: "request",
            account: "account",
            instrument: "instrument",
            side: OrderSide::Buy,
            price: &price,
            volume: 4,
            valid_until: Some(&date),
            condition: OrderCondition::Normal,
        })
        .unwrap();
        assert_eq!(value["price"], json!(12.50));
        assert_eq!(value["side"], "BUY");
        assert_eq!(value["volume"], 4);
    }
}
